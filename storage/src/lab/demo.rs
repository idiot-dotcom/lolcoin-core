//! Public, reproducible test identities. Never use these keys for real funds.

use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::policy::{Locks, Policy, Proof};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Input as Source, Output as Pay, Signing};
use lolcoin_core::utxo_v2::Snapshot;
use lolcoin_core::wire_v2::{Input, Output, Transaction};
use lolcoin_core::COINBASE_MATURITY;

fn key(port: u16) -> SigningKey {
    let mut seed = [0; 32];
    seed[..2].copy_from_slice(&port.to_be_bytes());
    SigningKey::from_bytes(&seed)
}

pub fn output(port: u16, amount: u64) -> Output {
    let public = key(port).verifying_key().to_bytes();
    let condition = Condition::new(&Policy {
        keys: &[public],
        threshold: 1,
        locks: Locks::default(),
    })
    .expect("fixed demo policy");
    Output { amount, condition }
}

pub fn payment(view: Snapshot<'_>, port: u16, recipient: u16) -> Result<Vec<u8>, String> {
    let mine = output(port, 1).condition.encode();
    let (point, coin) = view
        .coins
        .iter()
        .find(|(_, coin)| {
            coin.output.amount > 1
                && coin.output.condition.encode() == mine
                && (!coin.coinbase || view.height.saturating_sub(coin.height) >= COINBASE_MATURITY)
        })
        .ok_or("no mature demo output")?;
    let previous = Pay {
        amount: coin.output.amount,
        condition: &coin.output.condition,
    };
    let output = output(recipient, previous.amount - 1);
    let inputs = [Source {
        point: *point,
        previous,
    }];
    let outputs = [Pay {
        amount: output.amount,
        condition: &output.condition,
    }];
    let signing = Signing::new(view.network, &inputs, &outputs).map_err(|e| format!("{e:?}"))?;
    let message = signing.message(0).map_err(|e| format!("{e:?}"))?;
    let signature = key(port).sign(&message).to_bytes();
    let proofs = vec![Proof {
        index: 0,
        signature,
    }];
    Transaction {
        inputs: vec![Input {
            point: *point,
            proofs,
        }],
        outputs: vec![output],
    }
    .encode()
    .map_err(|e| format!("{e:?}"))
}
