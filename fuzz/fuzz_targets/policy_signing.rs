#![no_main]

use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use lolcoin_core::policy::{Error as PolicyError, Locks, Policy, Proof, SpendContext};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Error, Input, Output, Signing};
use lolcoin_core::transfer::OutPoint;
use std::sync::OnceLock;

static KEYS: OnceLock<[SigningKey; 3]> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let mut raw = [0u8; 32];
    let len = data.len().min(raw.len());
    raw[..len].copy_from_slice(&data[..len]);
    let keys = KEYS.get_or_init(|| {
        let mut keys = [1, 2, 3].map(|i| SigningKey::from_bytes(&[i; 32]));
        keys.sort_by_key(|key| key.verifying_key().to_bytes());
        keys
    });
    let public = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    let threshold = usize::from(raw[1] % 3) + 1;
    let time = u64::from_le_bytes(raw[8..16].try_into().unwrap()).max(1);
    let amount = u64::from_le_bytes(raw[16..24].try_into().unwrap());
    let locks = Locks {
        min_height: Some(101),
        min_mtp: Some(time),
    };
    let make = |threshold, locks| {
        Condition::new(&Policy { keys: &public, threshold, locks }).unwrap()
    };
    let original = make(threshold, locks);
    let ctx = SpendContext {
        created_at: 1,
        coinbase: true,
        spend_height: 101,
        previous_mtp: time,
    };
    let mut net = raw;
    let previous = Output { amount, condition: &original };
    let mut spent = [0, 1].map(|index| {
        let point = OutPoint { txid: raw, index };
        Input { point, previous }
    });
    let mut paid = [previous; 2];
    paid[1].amount ^= 1;
    let mut index = u32::from(raw[2] & 1);
    let tx = Signing::new(net, &spent, &paid).unwrap();
    let message = tx.message(index).unwrap();
    let mut proofs = Vec::new();
    for (index, key) in keys.iter().take(threshold).enumerate() {
        let signature = key.sign(&message).to_bytes();
        proofs.push(Proof { index, signature });
    }
    assert_eq!(tx.verify(index, ctx, &proofs), Ok(()));

    // Изменяем ровно одно поле. Обе блокировки остаются выполненными.
    let other = make(threshold % 3 + 1, locks);
    let unlocked = make(threshold, Locks::default());
    let slot = usize::from(raw[3] & 1);
    let byte = usize::from(raw[4] % 32);
    let bit = 1u8 << (raw[5] % 8);
    match raw[0] % 11 {
        0 => net[byte] ^= bit,
        1 => spent[slot].point.txid[byte] ^= bit,
        2 => spent[slot].point.index ^= 2,
        3 => spent[slot].previous.amount ^= 1,
        4 => spent[slot].previous.condition = &unlocked,
        5 => paid[slot].amount ^= 1,
        6 => paid[slot].condition = &other,
        7 => paid[slot].condition = &unlocked,
        8 => spent.swap(0, 1),
        9 => paid.swap(0, 1),
        _ => index ^= 1,
    }
    let changed = Signing::new(net, &spent, &paid).unwrap();
    assert_ne!(message, changed.message(index).unwrap());
    let expected = Err(Error::Policy(PolicyError::InvalidSignature));
    assert_eq!(changed.verify(index, ctx, &proofs), expected);
});
