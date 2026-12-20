use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::policy::{Error as PolicyError, Locks, Policy, Proof, SpendContext};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Error, Input, Output, Signing};
use lolcoin_core::transfer::OutPoint;

const NET: [u8; 32] = [7; 32];
const CTX: SpendContext = SpendContext {
    created_at: 1,
    coinbase: true,
    spend_height: 101,
    previous_mtp: 6000,
};
const INVALID: Result<(), Error> = Err(Error::Policy(PolicyError::InvalidSignature));

fn condition(m: usize, height: u64, time: u64, last: u8) -> Condition {
    let mut keys = [1, 2, last].map(|i| {
        let key = SigningKey::from_bytes(&[i; 32]);
        key.verifying_key().to_bytes()
    });
    keys.sort();
    let locks = Locks {
        min_height: Some(height),
        min_mtp: Some(time),
    };
    Condition::new(&Policy {
        keys: &keys,
        threshold: m,
        locks,
    })
    .unwrap()
}

fn inputs(condition: &Condition) -> [Input<'_>; 2] {
    let previous = Output {
        amount: 50,
        condition,
    };
    [0, 1].map(|index| {
        let point = OutPoint {
            txid: [9; 32],
            index,
        };
        Input { point, previous }
    })
}

fn outputs(condition: &Condition) -> [Output<'_>; 2] {
    [60, 39].map(|amount| Output { amount, condition })
}

fn sign(tx: &Signing<'_>) -> Vec<Proof> {
    let mut keys = [1, 2, 3].map(|i| SigningKey::from_bytes(&[i; 32]));
    keys.sort_by_key(|key| key.verifying_key().to_bytes());
    let message = tx.message(0).unwrap();
    let mut proofs = Vec::new();
    for (index, key) in keys.iter().take(2).enumerate() {
        let signature = key.sign(&message).to_bytes();
        proofs.push(Proof { index, signature });
    }
    assert_eq!(tx.verify(0, CTX, &proofs), Ok(()));
    proofs
}

#[test]
fn binds_threshold_keys_and_both_locks_on_new_outputs() {
    let original = condition(2, 101, 6000, 3);
    let spent = inputs(&original);
    let mut paid = outputs(&original);
    let tx = Signing::new(NET, &spent, &paid).unwrap();
    let proofs = sign(&tx);
    let changes = [
        condition(1, 101, 6000, 3),
        condition(2, 101, 6000, 4),
        condition(2, 100, 6000, 3),
        condition(2, 101, 5999, 3),
    ];
    for changed in &changes {
        paid[1].condition = changed;
        let altered = Signing::new(NET, &spent, &paid).unwrap();
        assert_eq!(altered.verify(0, CTX, &proofs), INVALID);
    }
}

#[test]
fn binds_previous_conditions_even_when_both_locks_allow_spending() {
    let original = condition(2, 101, 6000, 3);
    let changed = condition(2, 100, 5999, 3);
    let paid = outputs(&original);
    let spent = inputs(&original);
    let proofs = sign(&Signing::new(NET, &spent, &paid).unwrap());
    for index in 0..2 {
        let mut altered = spent;
        altered[index].previous.condition = &changed;
        let tx = Signing::new(NET, &altered, &paid).unwrap();
        assert_eq!(tx.verify(0, CTX, &proofs), INVALID);
    }
    // Даже при снижении порога и удалении второй подписи первая не подходит.
    let weaker = condition(1, 101, 6000, 3);
    let mut altered = spent;
    altered[0].previous.condition = &weaker;
    let tx = Signing::new(NET, &altered, &paid).unwrap();
    assert_eq!(tx.verify(0, CTX, &proofs[..1]), INVALID);
}

#[test]
fn binds_network_input_index_outpoints_amounts_and_order() {
    let original = condition(2, 101, 6000, 3);
    let spent = inputs(&original);
    let paid = outputs(&original);
    let tx = Signing::new(NET, &spent, &paid).unwrap();
    let proofs = sign(&tx);
    assert_eq!(tx.verify(1, CTX, &proofs), INVALID);
    assert_eq!(tx.message(u32::MAX), Err(Error::InvalidIndex));
    let check = |network, sources: &[Input], targets: &[Output]| {
        let altered = Signing::new(network, sources, targets).unwrap();
        assert_eq!(altered.verify(0, CTX, &proofs), INVALID);
    };
    check([8; 32], &spent, &paid);
    check(NET, &spent[..1], &paid);
    check(NET, &spent, &paid[..1]);
    let mut sources = spent;
    sources[1].point.txid[0] ^= 1;
    check(NET, &sources, &paid);
    sources = spent;
    sources[1].point.index = 2;
    check(NET, &sources, &paid);
    sources = spent;
    sources[1].previous.amount += 1;
    check(NET, &sources, &paid);
    sources = spent;
    sources.swap(0, 1);
    check(NET, &sources, &paid);
    let mut targets = paid;
    targets[1].amount -= 1;
    check(NET, &spent, &targets);
    targets = paid;
    targets.swap(0, 1);
    check(NET, &spent, &targets);
}

#[test]
fn rejects_empty_and_oversized_signing_data() {
    let original = condition(2, 101, 6000, 3);
    let spent = inputs(&original);
    let paid = outputs(&original);
    assert_eq!(Signing::new(NET, &[], &paid).err(), Some(Error::Empty));
    assert_eq!(Signing::new(NET, &spent, &[]).err(), Some(Error::Empty));
    for count in [8000, 16000] {
        let many = vec![paid[0]; count];
        let error = Signing::new(NET, &spent, &many).err();
        assert_eq!(error, Some(Error::TooLarge));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn python_messages_and_openssl_proofs_match_both_inputs() {
    let reference = std::process::Command::new("python3")
        .arg("tests/policy_signing_vectors.py")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&reference.stderr);
    assert!(reference.status.success(), "{errors}");
    let mut bytes = reference.stdout.as_slice();
    let first = condition(2, 101, 6000, 3);
    let second = condition(1, 1, 2, 3);
    let receiver = condition(3, 258, u64::MAX, 3);
    let mut spent = inputs(&first);
    spent[1].previous = Output {
        amount: 1 << 40,
        condition: &second,
    };
    let mut paid = outputs(&first);
    paid[0] = Output {
        amount: (1 << 40) + 10,
        condition: &receiver,
    };
    let tx = Signing::new(NET, &spent, &paid).unwrap();
    let cases: [(u32, &[usize]); 2] = [(0, &[0, 2]), (1, &[1])];
    for (input, indices) in cases {
        let message = tx.message(input).unwrap();
        let (expected, rest) = bytes.split_at(message.len());
        assert_eq!(expected, message.as_slice());
        bytes = rest;
        let mut proofs = Vec::new();
        for &index in indices {
            let (raw, rest) = bytes.split_at(64);
            let signature = raw.try_into().unwrap();
            proofs.push(Proof { index, signature });
            bytes = rest;
        }
        assert_eq!(tx.verify(input, CTX, &proofs), Ok(()));
        proofs[0].signature[0] ^= 1;
        assert_eq!(tx.verify(input, CTX, &proofs), INVALID);
    }
    assert!(bytes.is_empty());
}

#[test]
fn signing_body_budget_is_inclusive_to_the_byte() {
    let mut keys = Vec::new();
    for seed in 1..=16 {
        let key = SigningKey::from_bytes(&[seed; 32]);
        keys.push(key.verifying_key().to_bytes());
    }
    keys.sort();
    let make = |n| {
        Condition::new(&Policy {
            keys: &keys[..n],
            threshold: 1,
            locks: Locks::default(),
        })
        .unwrap()
    };
    let one = make(1);
    let full = make(16);
    let spent = inputs(&one);
    // 107 байт на счётчики и один вход. Выход занимает 31 + 32*N байт.
    let cases = [
        (999_999, 1868, 1837, 15),
        (1_000_000, 1867, 1838, 2),
        (1_000_001, 1866, 1838, 4),
    ];
    for (size, count, large, n) in cases {
        let middle = make(n);
        let mut paid = vec![outputs(&one)[0]; count];
        paid[..large].fill(outputs(&full)[0]);
        paid[large] = outputs(&middle)[0];
        let total = 107 + 63 * count + 480 * large + 32 * (n - 1);
        assert_eq!(total, size);
        let error = Signing::new(NET, &spent[..1], &paid).err();
        assert_eq!(error, (size > 1_000_000).then_some(Error::TooLarge));
    }
}
