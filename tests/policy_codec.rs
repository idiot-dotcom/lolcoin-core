use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::policy::{Locks, Policy, Proof, SpendContext};
use lolcoin_core::policy_codec::{Condition, Error, MAX_KEYS};

fn condition(keys: &[[u8; 32]], threshold: usize, locks: Locks) -> Result<Condition, Error> {
    Condition::new(&Policy {
        keys,
        threshold,
        locks,
    })
}

fn public(seed: u8) -> [u8; 32] {
    let key = SigningKey::from_bytes(&[seed; 32]);
    key.verifying_key().to_bytes()
}

#[test]
fn exact_layout_and_all_truncated_prefixes() {
    let key = public(1);
    let locks = Locks {
        min_height: Some(258),
        min_mtp: Some(u64::MAX),
    };
    let mut bytes = vec![1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 2];
    bytes.extend([255; 8]);
    bytes.extend(key);
    assert_eq!(condition(&[key], 1, locks).unwrap().encode(), bytes);
    let decoded = Condition::decode(&bytes).unwrap();
    assert_eq!(decoded.policy().locks.min_height, Some(258));
    assert_eq!(decoded.policy().locks.min_mtp, Some(u64::MAX));
    for end in 0..bytes.len() {
        assert!(Condition::decode(&bytes[..end]).is_err());
    }
    bytes.push(0);
    assert_eq!(Condition::decode(&bytes).unwrap_err(), Error::Length);
}

#[test]
fn rejects_bad_headers_and_noncanonical_keys() {
    let mut keys = [public(1), public(2)];
    keys.sort();
    let original = condition(&keys, 1, Locks::default()).unwrap().encode();
    let cases = [
        (0, 2, Error::Version),
        (1, 0, Error::Threshold),
        (1, 3, Error::Threshold),
        (2, 0, Error::Count),
        (2, 17, Error::Count),
        (2, 255, Error::Count),
        (2, 1, Error::Length),
    ];
    for (offset, value, error) in cases {
        let mut bytes = original.clone();
        bytes[offset] = value;
        assert_eq!(Condition::decode(&bytes).unwrap_err(), error);
    }
    let mut bytes = original;
    bytes[19..51].copy_from_slice(&keys[1]);
    assert_eq!(Condition::decode(&bytes).unwrap_err(), Error::KeyOrder);
    bytes[51..].copy_from_slice(&keys[0]);
    assert_eq!(Condition::decode(&bytes).unwrap_err(), Error::KeyOrder);
    bytes[19..51].fill(0);
    assert_eq!(Condition::decode(&bytes).unwrap_err(), Error::InvalidKey);
}

#[test]
fn no_lock_has_only_one_encoding() {
    let keys = [public(3)];
    for (min_height, min_mtp) in [(Some(0), None), (None, Some(0))] {
        let locks = Locks {
            min_height,
            min_mtp,
        };
        assert_eq!(condition(&keys, 1, locks).unwrap_err(), Error::ZeroLock);
    }
    let bytes = condition(&keys, 1, Locks::default()).unwrap().encode();
    assert_eq!(&bytes[3..19], &[0; 16]);
    let decoded = Condition::decode(&bytes).unwrap();
    assert_eq!(decoded.policy().locks.min_height, None);
    assert_eq!(decoded.policy().locks.min_mtp, None);
}

#[test]
fn verifies_sixteen_of_sixteen_after_round_trip_and_rejects_seventeen() {
    assert_eq!(MAX_KEYS, 16);
    let mut signers = Vec::new();
    for i in 1..=17 {
        signers.push(SigningKey::from_bytes(&[i; 32]));
    }
    signers.sort_by_key(|k| k.verifying_key().to_bytes());
    let mut keys = Vec::new();
    for signer in &signers {
        keys.push(signer.verifying_key().to_bytes());
    }
    let too_many = condition(&keys, 1, Locks::default());
    assert_eq!(too_many.unwrap_err(), Error::Count);
    let locks = Locks {
        min_height: Some(101),
        min_mtp: Some(6000),
    };
    let bytes = condition(&keys[..16], 16, locks).unwrap().encode();
    assert_eq!(bytes.len(), 531);
    let decoded = Condition::decode(&bytes).unwrap();
    assert_eq!(decoded.encode(), bytes);
    let context = SpendContext {
        created_at: 1,
        coinbase: true,
        spend_height: 101,
        previous_mtp: 6000,
    };
    let mut proofs = Vec::new();
    for (index, signer) in signers[..16].iter().enumerate() {
        let signature = signer.sign(b"test").to_bytes();
        proofs.push(Proof { index, signature });
    }
    let policy = decoded.policy();
    assert!(policy.verify(context, b"test", &proofs).is_ok());
    proofs.pop();
    assert!(policy.verify(context, b"test", &proofs).is_err());
}
