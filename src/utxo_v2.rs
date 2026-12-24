//! Experimental ordered v2 batches. Not activated in Devnet v1.

use crate::policy::SpendContext;
use crate::policy_signing::{self, Input, Signing};
use crate::transfer::OutPoint;
use crate::wire::BLOCK_LIMIT;
use crate::wire_v2::{self, Output, Transaction};
use std::collections::{BTreeMap, BTreeSet};

pub struct Coin {
    pub output: Output,
    pub height: u64,
    pub coinbase: bool,
}

pub type Utxos = BTreeMap<OutPoint, Coin>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    TooLarge,
    Wire(wire_v2::Error),
    Duplicate,
    Collision,
    Missing,
    InvalidAmount,
    Overflow,
    Overspend,
    Signing(policy_signing::Error),
}

pub struct Snapshot<'a> {
    pub network: [u8; 32],
    pub height: u64,
    pub previous_mtp: u64,
    pub coins: &'a Utxos,
}

fn add(total: u128, amount: u64) -> Result<u128, Error> {
    if amount == 0 {
        return Err(Error::InvalidAmount);
    }
    total.checked_add(u128::from(amount)).ok_or(Error::Overflow)
}

fn signing_output(output: &Output) -> policy_signing::Output<'_> {
    policy_signing::Output {
        amount: output.amount,
        condition: &output.condition,
    }
}

#[derive(Default)]
pub(crate) struct Changes {
    pub(crate) spent: BTreeSet<OutPoint>,
    pub(crate) created: Utxos,
    pub(crate) fees: u128,
}

/// Apply an ordered batch only after every transfer succeeds.
/// До завершения проверок исходные монеты не меняются.
pub fn apply_batch(
    coins: &mut Utxos,
    network: [u8; 32],
    height: u64,
    previous_mtp: u64,
    batch: &[&[u8]],
) -> Result<u128, Error> {
    let changes = Snapshot {
        network,
        height,
        previous_mtp,
        coins,
    }
    .prepare(batch)?;
    Ok(changes.commit(coins))
}

impl Changes {
    pub(crate) fn commit(self, coins: &mut Utxos) -> u128 {
        self.commit_tracking(coins, |_, _| {})
    }

    pub(crate) fn commit_tracking(
        self,
        coins: &mut Utxos,
        mut record: impl FnMut(OutPoint, Option<Coin>),
    ) -> u128 {
        for point in &self.spent {
            if let Some(previous) = coins.remove(point) {
                record(*point, Some(previous));
            }
        }
        for (point, coin) in self.created {
            // Потомок мог уже потратить выход родителя в этом же пакете.
            if !self.spent.contains(&point) {
                record(point, None);
                coins.insert(point, coin);
            }
        }
        self.fees
    }
}

impl Snapshot<'_> {
    /// Preview an ordered batch without changing the supplied UTXOs.
    pub fn validate(&self, batch: &[&[u8]]) -> Result<u128, Error> {
        Ok(self.prepare(batch)?.fees)
    }

    pub(crate) fn prepare(&self, batch: &[&[u8]]) -> Result<Changes, Error> {
        if batch.is_empty() {
            return Err(Error::Empty);
        }
        // Проверяем общий бюджет до разбора подписей и выделения памяти.
        let mut remaining = BLOCK_LIMIT;
        for bytes in batch {
            if bytes.is_empty() {
                return Err(Error::Empty);
            }
            remaining = remaining.checked_sub(bytes.len()).ok_or(Error::TooLarge)?;
        }

        let mut changes = Changes::default();
        for bytes in batch {
            let tx = Transaction::decode(bytes).map_err(Error::Wire)?;
            let fee = self.check(&tx, &mut changes.spent, |p| changes.created.get(p))?;
            changes.fees = changes.fees.checked_add(fee).ok_or(Error::Overflow)?;
            let txid = tx.txid(self.network).map_err(Error::Wire)?;
            for (i, output) in tx.outputs.into_iter().enumerate() {
                let index = u32::try_from(i).map_err(|_| Error::TooLarge)?;
                let point = OutPoint { txid, index };
                if self.coins.contains_key(&point) || changes.created.contains_key(&point) {
                    return Err(Error::Collision);
                }
                let coin = Coin {
                    output,
                    height: self.height,
                    coinbase: false,
                };
                changes.created.insert(point, coin);
            }
        }
        Ok(changes)
    }

    // Блок и очередь используют одну проверку с разными источниками родителей.
    pub(crate) fn check<'b>(
        &'b self,
        tx: &Transaction,
        seen: &mut BTreeSet<OutPoint>,
        pending: impl Fn(&OutPoint) -> Option<&'b Coin>,
    ) -> Result<u128, Error> {
        let mut sources = Vec::with_capacity(tx.inputs.len());
        let mut contexts = Vec::with_capacity(tx.inputs.len());
        let mut available = 0;
        for input in &tx.inputs {
            let point = input.point;
            if !seen.insert(point) {
                return Err(Error::Duplicate);
            }
            let coin = pending(&point)
                .or_else(|| self.coins.get(&point))
                .ok_or(Error::Missing)?;
            available = add(available, coin.output.amount)?;
            sources.push(Input {
                point,
                previous: signing_output(&coin.output),
            });
            contexts.push(SpendContext {
                created_at: coin.height,
                coinbase: coin.coinbase,
                spend_height: self.height,
                previous_mtp: self.previous_mtp,
            });
        }

        let mut spent = 0;
        let mut outputs = Vec::with_capacity(tx.outputs.len());
        for output in &tx.outputs {
            spent = add(spent, output.amount)?;
            outputs.push(signing_output(output));
        }
        let fee = available.checked_sub(spent).ok_or(Error::Overspend)?;
        let signing = Signing::new(self.network, &sources, &outputs).map_err(Error::Signing)?;
        for (i, (input, ctx)) in tx.inputs.iter().zip(contexts).enumerate() {
            // Число входов ограничено декодером и размером блока.
            signing
                .verify(i as u32, ctx, &input.proofs)
                .map_err(Error::Signing)?;
        }
        Ok(fee)
    }
}
