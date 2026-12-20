use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::policy::{Error, Locks, Policy, Proof, SpendContext};

const MESSAGE: &[u8] = b"test-only";
const SPEND: SpendContext = SpendContext {
    created_at: 1,
    coinbase: true,
    spend_height: 101,
    previous_mtp: 6000,
};

fn signers() -> [SigningKey; 3] {
    let mut keys = [1, 2, 3].map(|seed| SigningKey::from_bytes(&[seed; 32]));
    keys.sort_by_key(|key| key.verifying_key().to_bytes());
    keys
}

fn proof(keys: &[SigningKey], index: usize) -> Proof {
    Proof {
        index,
        signature: keys[index].sign(MESSAGE).to_bytes(),
    }
}

fn policy(keys: &[[u8; 32]], threshold: usize) -> Policy<'_> {
    Policy {
        keys,
        threshold,
        locks: Locks::default(),
    }
}

#[test]
fn accepts_single_nonadjacent_and_unanimous_signers() {
    let keys = signers();
    let public = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    for indices in [vec![0], vec![0, 2], vec![0, 1, 2]] {
        let count = if indices.len() == 1 { 1 } else { 3 };
        let rule = policy(&public[..count], indices.len());
        let proofs: Vec<_> = indices.into_iter().map(|i| proof(&keys, i)).collect();
        assert_eq!(rule.verify(SPEND, MESSAGE, &proofs), Ok(()));
    }
}

#[test]
fn rejects_impossible_threshold_and_wrong_proof_count() {
    let keys = signers();
    let public = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    for threshold in [0, 4] {
        let result = policy(&public, threshold).verify(SPEND, MESSAGE, &[]);
        assert_eq!(result, Err(Error::Threshold));
    }
    let rule = policy(&public, 2);
    let proofs = [0, 1, 2].map(|i| proof(&keys, i));
    for count in [1, 3] {
        let result = rule.verify(SPEND, MESSAGE, &proofs[..count]);
        assert_eq!(result, Err(Error::SignatureCount));
    }
}

#[test]
fn rejects_duplicate_unsorted_and_weak_unused_keys() {
    let keys = signers();
    let [a, b, c] = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    let proofs = [proof(&keys, 1)];
    for public in [[a, b, b], [c, b, a]] {
        let result = policy(&public, 1).verify(SPEND, MESSAGE, &proofs);
        assert_eq!(result, Err(Error::KeyOrder));
    }
    let result = policy(&[[0; 32], b, c], 1).verify(SPEND, MESSAGE, &proofs);
    assert_eq!(result, Err(Error::InvalidKey));
}

#[test]
fn rejects_repeated_reversed_and_unknown_signer_indices() {
    let keys = signers();
    let public = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    let rule = policy(&public, 2);
    for indices in [[1, 1], [2, 0]] {
        let proofs = indices.map(|i| proof(&keys, i));
        assert_eq!(
            rule.verify(SPEND, MESSAGE, &proofs),
            Err(Error::SignerOrder)
        );
    }
    let mut proofs = [proof(&keys, 0), proof(&keys, 1)];
    proofs[1].index = usize::MAX;
    let result = rule.verify(SPEND, MESSAGE, &proofs);
    assert_eq!(result, Err(Error::UnknownSigner));
}

#[test]
fn binds_each_signature_to_its_key_and_message() {
    let keys = signers();
    let public = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    let rule = policy(&public, 2);
    let mut proofs = [proof(&keys, 0), proof(&keys, 2)];
    let invalid = Err(Error::InvalidSignature);
    assert_eq!(rule.verify(SPEND, b"changed", &proofs), invalid);
    proofs[1].signature = proofs[0].signature;
    assert_eq!(rule.verify(SPEND, MESSAGE, &proofs), invalid);
}

#[test]
fn both_locks_are_inclusive_and_apply_to_signed_spends() {
    let keys = signers();
    let public = keys.each_ref().map(|key| key.verifying_key().to_bytes());
    let mut rule = policy(&public, 2);
    rule.locks = Locks {
        min_height: Some(102),
        min_mtp: Some(6000),
    };
    let proofs = [proof(&keys, 0), proof(&keys, 2)];
    for spend_height in 101..=103 {
        for previous_mtp in 5999..=6001 {
            let context = SpendContext {
                spend_height,
                previous_mtp,
                ..SPEND
            };
            let expected = if spend_height < 102 {
                Err(Error::HeightLocked)
            } else if previous_mtp < 6000 {
                Err(Error::TimeLocked)
            } else {
                Ok(())
            };
            assert_eq!(rule.verify(context, MESSAGE, &proofs), expected);
        }
    }
}

#[test]
fn maturity_is_independent_and_height_cannot_wrap() {
    let locks = Locks::default();
    let mut context = SPEND;
    context.spend_height = 100;
    assert_eq!(locks.check(context), Err(Error::Immature));
    assert_eq!(locks.check(SPEND), Ok(()));
    context.coinbase = false;
    assert_eq!(locks.check(context), Ok(()));
    context.created_at = u64::MAX;
    assert_eq!(locks.check(context), Err(Error::Immature));
    context.spend_height = u64::MAX;
    assert_eq!(locks.check(context), Ok(()));
    context.coinbase = true;
    assert_eq!(locks.check(context), Err(Error::Immature));
}
