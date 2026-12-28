//! Single-key, unlocked loldev outputs. Never use the public demo signers here.
use super::{debug, Node, POOL};
use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::v2::NETWORK_ID;
use lolcoin_core::mempool::v2::Mempool;
use lolcoin_core::policy::{Locks, Policy, Proof, SpendContext};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Input as Source, Output as Pay, Signing};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::utxo_v2::{Coin, Snapshot};
use lolcoin_core::wire_v2::{Input, Output, Transaction};
use std::collections::BTreeSet;

type Key = [u8; 32];

#[derive(Default)]
pub struct Balance {
    pub available: u128,
    pub immature: u128,
    pub reserved: u128,
    pub pending: u128,
}

pub(super) fn owns(output: &Output, key: Key) -> bool {
    let policy = output.condition.policy();
    policy.keys == [key]
        && policy.threshold == 1
        && policy.locks.min_height.is_none()
        && policy.locks.min_mtp.is_none()
}

pub(super) fn mature(view: &Snapshot<'_>, coin: &Coin) -> bool {
    let context = SpendContext {
        created_at: coin.height,
        coinbase: coin.coinbase,
        spend_height: view.height,
        previous_mtp: view.previous_mtp,
    };
    coin.output.condition.policy().locks.check(context).is_ok()
}

fn output(key: Key, amount: u64) -> Result<Output, String> {
    let condition = Condition::new(&Policy {
        keys: &[key],
        threshold: 1,
        locks: Locks::default(),
    })
    .map_err(debug)?;
    Ok(Output { amount, condition })
}

fn pay(out: &Output) -> Pay<'_> {
    Pay {
        amount: out.amount,
        condition: &out.condition,
    }
}

impl Node {
    fn wallet_view(&self) -> Result<Snapshot<'_>, String> {
        let view = self.store.chain().snapshot();
        if view.network != NETWORK_ID {
            return Err("requires closed devnet".into());
        }
        Ok(view)
    }

    // Count only the unspent leaves of the validated local pending graph.
    fn reservations(&self, key: Key) -> Result<(BTreeSet<OutPoint>, u128), String> {
        let mut spent = BTreeSet::new();
        let mut incoming = Vec::new();
        for raw in &self.pending {
            let tx = Transaction::decode(raw).map_err(debug)?;
            let txid = tx.txid(NETWORK_ID).map_err(debug)?;
            spent.extend(tx.inputs.iter().map(|i| i.point));
            for (i, out) in tx.outputs.iter().enumerate() {
                if owns(out, key) {
                    let point = OutPoint {
                        txid,
                        index: i as u32,
                    };
                    incoming.push((point, out.amount));
                }
            }
        }
        let pending = incoming
            .iter()
            .filter(|(point, _)| !spent.contains(point))
            .map(|(_, amount)| u128::from(*amount))
            .sum();
        Ok((spent, pending))
    }

    pub fn balance(&self, key: Key) -> Result<Balance, String> {
        let view = self.wallet_view()?;
        let (spent, pending) = self.reservations(key)?;
        let mut result = Balance {
            pending,
            ..Balance::default()
        };
        for (point, coin) in view.coins {
            if !owns(&coin.output, key) {
                continue;
            }
            let amount = u128::from(coin.output.amount);
            if spent.contains(point) {
                result.reserved += amount;
            } else if mature(&view, coin) {
                result.available += amount;
            } else {
                result.immature += amount;
            }
        }
        Ok(result)
    }

    /// Spend confirmed coins only. The caller supplies an explicit fee in atoms.
    pub fn send(
        &mut self,
        signer: &SigningKey,
        to: Key,
        amount: u64,
        fee: u64,
    ) -> Result<[u8; 32], String> {
        let from = signer.verifying_key().to_bytes();
        if amount == 0 || fee == 0 || from == to {
            return Err("expected a different recipient and positive amount and fee".into());
        }
        let view = self.wallet_view()?;
        let (spent, _) = self.reservations(from)?;
        let target = u128::from(amount) + u128::from(fee);
        let mut total = 0u128;
        let mut inputs = Vec::new();
        for (point, coin) in view.coins {
            if spent.contains(point) || !owns(&coin.output, from) || !mature(&view, coin) {
                continue;
            }
            inputs.push(Source {
                point: *point,
                previous: pay(&coin.output),
            });
            total += u128::from(coin.output.amount);
            if total >= target || inputs.len() == 256 {
                break;
            }
        }
        if total < target {
            return Err("insufficient available amount within 256 inputs".into());
        }
        let mut outputs = vec![output(to, amount)?];
        if total > target {
            outputs.push(output(from, (total - target) as u64)?);
        }
        let targets: Vec<_> = outputs.iter().map(pay).collect();
        let signing = Signing::new(view.network, &inputs, &targets).map_err(debug)?;
        let mut signed = Vec::new();
        for (index, source) in inputs.iter().enumerate() {
            let message = signing.message(index as u32).map_err(debug)?;
            let signature = signer.sign(&message).to_bytes();
            signed.push(Input {
                point: source.point,
                proofs: vec![Proof {
                    index: 0,
                    signature,
                }],
            });
        }
        let raw = Transaction {
            inputs: signed,
            outputs,
        }
        .encode()
        .map_err(debug)?;
        let mut pool = Mempool::new(view, POOL);
        for prior in &self.pending {
            pool.admit(prior).map_err(debug)?;
        }
        let id = pool.admit(&raw).map_err(debug)?;
        self.pending = pool.into_ordered();
        Ok(id)
    }
}
