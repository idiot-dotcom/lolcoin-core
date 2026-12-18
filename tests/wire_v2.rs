use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::policy::{Locks, Policy, Proof, SpendContext};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Input as Source, Output as Pay, Signing};
use lolcoin_core::transfer::{OutPoint, Output as LegacyOutput};
use lolcoin_core::wire::{self, BLOCK_LIMIT};
use lolcoin_core::wire_v2::{Error, Input, Output, Transaction};

fn key() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}

fn condition() -> Condition {
    let owner = key().verifying_key().to_bytes();
    Condition::new(&Policy {
        keys: &[owner],
        threshold: 1,
        locks: Locks::default(),
    })
    .unwrap()
}

fn fixture() -> Transaction {
    let point = OutPoint {
        txid: [9; 32],
        index: 258,
    };
    let proof = Proof {
        index: 0,
        signature: [7; 64],
    };
    let input = Input {
        point,
        proofs: vec![proof],
    };
    let output = Output {
        amount: 49,
        condition: condition(),
    };
    Transaction {
        inputs: vec![input],
        outputs: vec![output],
    }
}

fn message(tx: &Transaction) -> Vec<u8> {
    let previous = Pay {
        amount: 50,
        condition: &condition(),
    };
    let source = Source {
        point: tx.inputs[0].point,
        previous,
    };
    let target = Pay {
        amount: tx.outputs[0].amount,
        condition: &tx.outputs[0].condition,
    };
    let inputs = [source];
    let signing = Signing::new([5; 32], &inputs, &[target]).unwrap();
    signing.message(0).unwrap()
}

#[test]
fn signature_survives_round_trip_but_not_an_amount_change() {
    let mut tx = fixture();
    let signed = message(&tx);
    tx.inputs[0].proofs[0].signature = key().sign(&signed).to_bytes();
    let bytes = tx.encode().unwrap();
    assert_eq!(bytes.len(), 178);
    let mut decoded = Transaction::decode(&bytes).unwrap();
    assert_eq!(decoded.encode().unwrap(), bytes);
    assert_eq!(message(&decoded), signed);
    let ctx = SpendContext {
        created_at: 1,
        coinbase: true,
        spend_height: 101,
        previous_mtp: 6000,
    };
    let previous = condition();
    let verify = |tx: &Transaction| {
        let proofs = &tx.inputs[0].proofs;
        previous.policy().verify(ctx, &message(tx), proofs)
    };
    assert!(verify(&decoded).is_ok());
    decoded.outputs[0].amount -= 1;
    assert!(verify(&decoded).is_err());
}

#[test]
fn versions_and_transaction_kinds_are_separate() {
    let mut bytes = fixture().encode().unwrap();
    let error = wire::Transaction::decode(&bytes).err();
    assert_eq!(error, Some(wire::Error::Version));
    bytes[4] = 1;
    assert_eq!(Transaction::decode(&bytes).err(), Some(Error::Kind));
    let out = LegacyOutput {
        amount: 1,
        owner: key().verifying_key().to_bytes(),
    };
    let reward = wire::Transaction::Coinbase(1, vec![out]);
    let legacy = reward.encode().unwrap();
    assert_eq!(Transaction::decode(&legacy).err(), Some(Error::Version));
    assert!(wire::Transaction::decode(&legacy).is_ok());
}

#[test]
fn rejects_truncated_trailing_and_malformed_fields() {
    let bytes = fixture().encode().unwrap();
    for end in 0..bytes.len() {
        assert!(Transaction::decode(&bytes[..end]).is_err());
    }
    for offset in [5, 45, 57] {
        let mut bad = bytes.clone();
        bad[offset..offset + 4].fill(255);
        assert!(Transaction::decode(&bad).is_err());
        bad[offset..offset + 4].fill(0);
        assert!(Transaction::decode(&bad).is_err());
    }
    for (offset, value) in [(61, 2), (62, 0), (112, 0), (112, 17), (113, 16)] {
        let mut bad = bytes.clone();
        bad[offset] = value;
        assert!(Transaction::decode(&bad).is_err());
    }
    let mut bad = bytes;
    bad.push(0);
    assert_eq!(Transaction::decode(&bad).err(), Some(Error::Trailing));
}

#[test]
fn ordered_proofs_stay_with_their_own_input() {
    let mut tx = fixture();
    let mut other = fixture().inputs.remove(0);
    other.point.index = 99;
    other.proofs[0].index = 15;
    other.proofs[0].signature = [2; 64];
    tx.inputs.push(other);
    for index in 1..16 {
        let signature = [index as u8; 64];
        tx.inputs[0].proofs.push(Proof { index, signature });
    }
    let mut bytes = tx.encode().unwrap();
    let decoded = Transaction::decode(&bytes).unwrap();
    assert_eq!(decoded.inputs[0].proofs.len(), 16);
    assert_eq!(decoded.inputs[1].proofs[0].signature, [2; 64]);
    assert_eq!(decoded.encode().unwrap(), bytes);
    // Второй подписант первого входа повторяет первый индекс.
    bytes[113 + 36 + 65] = 0;
    assert_eq!(Transaction::decode(&bytes).err(), Some(Error::Signer));
    tx.inputs[0].proofs.swap(0, 1);
    assert_eq!(tx.encode(), Err(Error::Signer));
    tx.inputs[0].proofs.clear();
    assert_eq!(tx.encode(), Err(Error::Count));
}

#[test]
fn byte_budget_is_checked_before_parsing() {
    let tx = fixture();
    let bytes = tx.encode().unwrap();
    let mut large = bytes[..49].to_vec();
    // Один вход, 15 859 выходов, у 24 из них по два ключа.
    large[45..49].copy_from_slice(&15859u32.to_be_bytes());
    let second = SigningKey::from_bytes(&[2; 32]);
    let mut keys = [key(), second].map(|k| k.verifying_key().to_bytes());
    keys.sort();
    let pair = Condition::new(&Policy {
        keys: &keys,
        threshold: 1,
        locks: Locks::default(),
    })
    .unwrap();
    for _ in 0..24 {
        large.extend(1u64.to_be_bytes());
        large.extend(83u32.to_be_bytes());
        large.extend(pair.encode());
    }
    for _ in 24..15859 {
        large.extend_from_slice(&bytes[49..112]);
    }
    large.extend_from_slice(&bytes[112..]);
    assert_eq!(large.len(), BLOCK_LIMIT);
    let decoded = Transaction::decode(&large).unwrap();
    assert_eq!(decoded.encode().unwrap(), large);
    large.push(0);
    assert_eq!(Transaction::decode(&large).err(), Some(Error::Size));
}
