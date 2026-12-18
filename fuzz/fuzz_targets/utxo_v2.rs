#![no_main]

use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use lolcoin_core::mempool::v2::{Error as PoolError, Mempool};
use lolcoin_core::policy::{Error as PolicyError, Locks, Policy, Proof};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Error as SignError, Input as Source, Output as Pay, Signing};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::utxo_v2::{apply_batch, Coin, Error, Snapshot, Utxos};
use lolcoin_core::wire_v2::{Input, Output, Transaction};
use std::sync::OnceLock;

static KEY: OnceLock<SigningKey> = OnceLock::new();
const NET: [u8; 32] = [9; 32];

fn denied(reason: PolicyError) -> Result<u128, Error> {
    Err(Error::Signing(SignError::Policy(reason)))
}

fuzz_target!(|data: &[u8]| {
    let mut raw = [0; 25];
    let len = raw.len().min(data.len());
    raw[..len].copy_from_slice(&data[..len]);
    let mode = raw[0] % 10;
    let a = u64::from_le_bytes(raw[1..9].try_into().unwrap()).max(1);
    let b = u64::from_le_bytes(raw[9..17].try_into().unwrap()).max(1);
    let arbitrary = u64::from_le_bytes(raw[17..].try_into().unwrap());
    let amount = if mode == 0 { arbitrary } else { a };
    let key = KEY.get_or_init(|| SigningKey::from_bytes(&[1; 32]));
    let keys = [key.verifying_key().to_bytes()];
    let locks = Locks { min_height: Some(101), min_mtp: Some(6000) };
    let output = |amount| {
        let condition = Condition::new(&Policy { keys: &keys, threshold: 1, locks }).unwrap();
        Output { amount, condition }
    };
    let mut coins = Utxos::new();
    for (index, value) in [a, b].into_iter().enumerate() {
        let point = OutPoint { txid: [7; 32], index: index as u32 };
        coins.insert(point, Coin { output: output(value), height: 1, coinbase: index == 0 });
    }
    let mut sources = Vec::new();
    for (&point, coin) in &coins {
        let previous = Pay { amount: coin.output.amount, condition: &coin.output.condition };
        sources.push(Source { point, previous });
    }
    let target = output(amount);
    let paid = Pay { amount, condition: &target.condition };
    let signing = Signing::new(NET, &sources, &[paid]).unwrap();
    let mut inputs = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let message = signing.message(i as u32).unwrap();
        let signature = key.sign(&message).to_bytes();
        let proofs = vec![Proof { index: 0, signature }];
        inputs.push(Input { point: source.point, proofs });
    }
    let mut tx = Transaction { inputs, outputs: vec![target] };
    let mut view = Snapshot { network: NET, height: 101, previous_mtp: 6000, coins: &coins };
    let valid = tx.encode().unwrap();
    let created = OutPoint { txid: tx.txid(NET).unwrap(), index: 0 };
    let total = u128::from(a) + u128::from(b);
    let baseline = if amount == 0 {
        Err(Error::InvalidAmount)
    } else if u128::from(amount) > total {
        Err(Error::Overspend)
    } else {
        Ok(total - u128::from(amount))
    };
    assert_eq!(view.validate(&[&valid]), baseline);
    let mut pool = Mempool::new(
        Snapshot { network: NET, height: 101, previous_mtp: 6000, coins: &coins },
        valid.len(),
    );
    assert_eq!(pool.admit(&valid).is_ok(), baseline.is_ok());
    if baseline.is_ok() {
        assert_eq!(pool.select(valid.len()), vec![valid.as_slice()]);
        assert!(pool.select(valid.len() - 1).is_empty());
        assert_eq!(pool.admit(&valid), Err(PoolError::Duplicate));
        assert_eq!(view.validate(&pool.select(valid.len())), baseline);
    } else {
        assert_eq!(pool.used_bytes(), 0);
    }
    if mode == 0 {
        return;
    }
    let expected = match mode {
        1 => {
            tx.inputs[1].point.index = 0;
            Err(Error::Duplicate)
        }
        2 => {
            tx.inputs[1].point.index = 2;
            Err(Error::Missing)
        }
        3 => {
            tx.inputs[1].proofs[0].signature[63] |= 128;
            denied(PolicyError::InvalidSignature)
        }
        4 => {
            view.height = 100;
            denied(PolicyError::Immature)
        }
        5 => {
            view.previous_mtp = 5999;
            denied(PolicyError::TimeLocked)
        }
        6 => {
            view.network[0] ^= 1;
            denied(PolicyError::InvalidSignature)
        }
        7 => Err(Error::Duplicate),
        8 => {
            tx.outputs[0].amount = 0;
            Err(Error::InvalidAmount)
        }
        _ => {
            tx.inputs.swap(0, 1);
            denied(PolicyError::InvalidSignature)
        }
    };
    let altered = tx.encode().unwrap();
    let result = if mode == 7 {
        view.validate(&[&valid, &altered])
    } else {
        view.validate(&[&altered])
    };
    assert_eq!(result, expected);
    let network = view.network;
    let height = view.height;
    let mtp = view.previous_mtp;
    view.network = NET;
    view.height = 101;
    view.previous_mtp = 6000;
    assert_eq!(view.validate(&[&valid]), Ok(u128::from(b)));
    let mut batch = vec![altered.as_slice()];
    if mode == 7 {
        batch.insert(0, valid.as_slice());
    }
    assert_eq!(apply_batch(&mut coins, network, height, mtp, &batch), expected);
    assert_eq!(coins.len(), 2);
    assert_eq!(apply_batch(&mut coins, NET, 101, 6000, &[&valid]), Ok(u128::from(b)));
    assert_eq!(coins.len(), 1);
    assert_eq!(coins[&created].output.amount, a);
    assert_eq!(apply_batch(&mut coins, NET, 101, 6000, &[&valid]), Err(Error::Missing));
});
