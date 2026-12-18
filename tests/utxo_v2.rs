use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::policy::{Error as PolicyError, Locks, Policy, Proof};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Error as SignError, Input as Source, Output as Pay, Signing};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::utxo_v2::{apply_batch, Coin, Error, Snapshot, Utxos};
use lolcoin_core::wire::BLOCK_LIMIT;
use lolcoin_core::wire_v2::{self, Input, Output, Transaction};

const NET: [u8; 32] = [9; 32];

fn point(index: u32) -> OutPoint {
    OutPoint {
        txid: [7; 32],
        index,
    }
}

fn signers() -> [SigningKey; 3] {
    let mut keys = [1, 2, 3].map(|i| SigningKey::from_bytes(&[i; 32]));
    keys.sort_by_key(|k| k.verifying_key().to_bytes());
    keys
}

fn output(amount: u64) -> Output {
    let keys = signers().map(|k| k.verifying_key().to_bytes());
    let locks = Locks {
        min_height: Some(101),
        min_mtp: Some(6000),
    };
    let condition = Condition::new(&Policy {
        keys: &keys,
        threshold: 2,
        locks,
    })
    .unwrap();
    Output { amount, condition }
}

fn coins(amounts: &[u64]) -> Utxos {
    let mut coins = Utxos::new();
    for (i, &amount) in amounts.iter().enumerate() {
        let coin = Coin {
            output: output(amount),
            height: 1,
            coinbase: i == 0,
        };
        coins.insert(point(i as u32), coin);
    }
    coins
}

fn snapshot(coins: &Utxos) -> Snapshot<'_> {
    Snapshot {
        network: NET,
        height: 101,
        previous_mtp: 6000,
        coins,
    }
}

fn pay(out: &Output) -> Pay<'_> {
    Pay {
        amount: out.amount,
        condition: &out.condition,
    }
}

fn signed(coins: &Utxos, indices: &[u32], amounts: &[u64]) -> Transaction {
    let points: Vec<_> = indices.iter().copied().map(point).collect();
    spend(coins, &points, amounts, [0, 2])
}

fn spend(set: &Utxos, points: &[OutPoint], amounts: &[u64], quorum: [usize; 2]) -> Transaction {
    let mut sources = Vec::new();
    for &point in points {
        let previous = pay(&set[&point].output);
        sources.push(Source { point, previous });
    }
    let outputs: Vec<_> = amounts.iter().copied().map(output).collect();
    let targets: Vec<_> = outputs.iter().map(pay).collect();
    let signing = Signing::new(NET, &sources, &targets).unwrap();
    let keys = signers();
    let mut inputs = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let message = signing.message(i as u32).unwrap();
        let mut proofs = Vec::new();
        for index in quorum {
            let signature = keys[index].sign(&message).to_bytes();
            proofs.push(Proof { index, signature });
        }
        let point = source.point;
        inputs.push(Input { point, proofs });
    }
    Transaction { inputs, outputs }
}

fn denied(reason: PolicyError) -> Result<u128, Error> {
    Err(Error::Signing(SignError::Policy(reason)))
}

#[test]
fn fees_are_exact_even_above_u64_and_can_be_zero() {
    let set = coins(&[u64::MAX, u64::MAX, 10]);
    let view = snapshot(&set);
    let large = signed(&set, &[0, 1], &[1]).encode().unwrap();
    let free = signed(&set, &[2], &[10]).encode().unwrap();
    assert_eq!(view.validate(&[&free]), Ok(0));
    let expected = 2 * u128::from(u64::MAX) - 1;
    assert_eq!(view.validate(&[&large, &free]), Ok(expected));
    let split = signed(&set, &[0, 1], &[u64::MAX, u64::MAX - 3]);
    assert_eq!(view.validate(&[&split.encode().unwrap()]), Ok(3));
}

#[test]
fn valid_signatures_cannot_create_value_or_spend_a_missing_coin() {
    let set = coins(&[50, 30]);
    let view = snapshot(&set);
    let over = signed(&set, &[0], &[40, 11]).encode().unwrap();
    let zero = signed(&set, &[0], &[0]).encode().unwrap();
    assert_eq!(view.validate(&[&over]), Err(Error::Overspend));
    assert_eq!(view.validate(&[&zero]), Err(Error::InvalidAmount));
    let bytes = signed(&set, &[1], &[20]).encode().unwrap();
    let smaller = coins(&[50]);
    let result = snapshot(&smaller).validate(&[&bytes]);
    assert_eq!(result, Err(Error::Missing));
}

#[test]
fn duplicate_spends_fail_within_and_across_transfers() {
    let set = coins(&[50, 30]);
    let view = snapshot(&set);
    let twice = signed(&set, &[0, 0], &[99]).encode().unwrap();
    let a = signed(&set, &[0], &[40]).encode().unwrap();
    let b = signed(&set, &[1, 0], &[70]).encode().unwrap();
    assert_eq!(view.validate(&[&twice]), Err(Error::Duplicate));
    assert_eq!(view.validate(&[&a, &b]), Err(Error::Duplicate));
    assert_eq!(view.validate(&[&b]), Ok(10));
    assert_eq!(view.validate(&[&a]), Ok(10));
}

#[test]
fn late_signature_failure_does_not_reserve_earlier_inputs() {
    let set = coins(&[50, 30, 25]);
    let view = snapshot(&set);
    let first = signed(&set, &[0], &[49]).encode().unwrap();
    let mut second = signed(&set, &[1, 2], &[50]);
    let good = second.encode().unwrap();
    second.inputs[1].proofs[1].signature[0] ^= 1;
    let bad = second.encode().unwrap();
    let invalid = denied(PolicyError::InvalidSignature);
    assert_eq!(view.validate(&[&first, &bad]), invalid);
    assert_eq!(view.validate(&[&first, &good]), Ok(6));
    second.inputs[1].proofs.pop();
    let short = second.encode().unwrap();
    let missing = denied(PolicyError::SignatureCount);
    assert_eq!(view.validate(&[&short]), missing);
}

#[test]
fn trusted_amount_and_network_are_bound_to_the_signature() {
    let set = coins(&[50]);
    let bytes = signed(&set, &[0], &[49]).encode().unwrap();
    let mut view = snapshot(&set);
    view.network[0] ^= 1;
    let invalid = denied(PolicyError::InvalidSignature);
    assert_eq!(view.validate(&[&bytes]), invalid);
    let changed = coins(&[51]);
    assert_eq!(snapshot(&changed).validate(&[&bytes]), invalid);
}

#[test]
fn snapshot_enforces_maturity_height_and_previous_mtp() {
    let set = coins(&[50, 50]);
    let reward = signed(&set, &[0], &[49]).encode().unwrap();
    let regular = signed(&set, &[1], &[49]).encode().unwrap();
    let mut view = snapshot(&set);
    view.height = 100;
    assert_eq!(view.validate(&[&reward]), denied(PolicyError::Immature));
    let early = denied(PolicyError::HeightLocked);
    assert_eq!(view.validate(&[&regular]), early);
    view.height = 101;
    view.previous_mtp = 5999;
    let locked = denied(PolicyError::TimeLocked);
    assert_eq!(view.validate(&[&reward]), locked);
    view.previous_mtp = 6000;
    assert_eq!(view.validate(&[&reward, &regular]), Ok(2));
}

#[test]
fn checks_batch_size_before_decoding() {
    let set = Utxos::new();
    let view = snapshot(&set);
    let bytes = vec![0; BLOCK_LIMIT];
    assert_eq!(view.validate(&[]), Err(Error::Empty));
    assert_eq!(view.validate(&[&[]]), Err(Error::Empty));
    let at_limit = Err(Error::Wire(wire_v2::Error::Version));
    assert_eq!(view.validate(&[&bytes]), at_limit);
    let over = view.validate(&[&bytes, &[0]]);
    assert_eq!(over, Err(Error::TooLarge));
}

#[test]
fn validates_a_batch_of_independently_signed_transfers() {
    let set = coins(&[50; 256]);
    let mut bytes = Vec::new();
    for i in 0..256 {
        bytes.push(signed(&set, &[i], &[49]).encode().unwrap());
    }
    let batch: Vec<_> = bytes.iter().map(Vec::as_slice).collect();
    assert_eq!(snapshot(&set).validate(&batch), Ok(256));
}

fn apply(set: &mut Utxos, batch: &[&[u8]]) -> Result<u128, Error> {
    apply_batch(set, NET, 101, 6000, batch)
}

#[test]
fn txid_ignores_quorum_but_full_merkle_root_commits_to_proofs() {
    use lolcoin_core::wire::merkle_root;
    use sha2::{Digest, Sha256};

    let set = coins(&[50]);
    let mut a = signed(&set, &[0], &[48]);
    let b = spend(&set, &[point(0)], &[48], [1, 2]);
    let x = a.encode().unwrap();
    let y = b.encode().unwrap();
    assert_eq!(snapshot(&set).validate(&[&x]), Ok(2));
    assert_eq!(snapshot(&set).validate(&[&y]), Ok(2));
    let id = a.txid(NET).unwrap();
    assert_eq!(id, b.txid(NET).unwrap());
    assert_ne!(id, a.txid([8; 32]).unwrap());
    let root = merkle_root(NET, &[&x]).unwrap();
    assert_ne!(root, merkle_root(NET, &[&y]).unwrap());

    // Один вход с двумя подписями занимает в конце 1 + 2 * 65 байт.
    let mut hash = Sha256::new();
    hash.update(b"LOLCOIN/TX-BODY/V2");
    hash.update(NET);
    hash.update(&x[..x.len() - 131]);
    let expected: [u8; 32] = hash.finalize().into();
    assert_eq!(id, expected);
    a.inputs[0].proofs.clear();
    assert_eq!(a.txid(NET).unwrap(), id);
    a.outputs[0].amount -= 1;
    assert_ne!(a.txid(NET).unwrap(), id);
}

#[test]
fn applying_a_transfer_persists_the_spend_and_preserves_change() {
    let mut set = coins(&[50, 10]);
    let tx = signed(&set, &[0], &[30, 19]);
    let bytes = tx.encode().unwrap();
    let txid = tx.txid(NET).unwrap();
    assert_eq!(apply(&mut set, &[&bytes]), Ok(1));
    assert!(!set.contains_key(&point(0)));
    assert_eq!(set[&point(1)].output.amount, 10);
    for (index, amount) in [(0, 30), (1, 19)] {
        let coin = &set[&OutPoint { txid, index }];
        assert_eq!(coin.height, 101);
        assert!(!coin.coinbase);
        assert_eq!(coin.output.amount, amount);
        let expected = tx.outputs[index as usize].condition.encode();
        assert_eq!(coin.output.condition.encode(), expected);
    }
    assert_eq!(apply(&mut set, &[&bytes]), Err(Error::Missing));
    assert_eq!(set.len(), 3);
}

#[test]
fn ordered_batch_removes_intermediate_outputs_and_rolls_back_on_error() {
    let mut set = coins(&[50]);
    let parent = signed(&set, &[0], &[49]);
    let txid = parent.txid(NET).unwrap();
    let link = OutPoint { txid, index: 0 };
    let first = parent.encode().unwrap();
    let mut staged = coins(&[50]);
    apply(&mut staged, &[&first]).unwrap();
    let mut child = spend(&staged, &[link], &[47], [1, 2]);
    let last = OutPoint {
        txid: child.txid(NET).unwrap(),
        index: 0,
    };
    let second = child.encode().unwrap();
    child.inputs[0].proofs[1].signature[0] ^= 1;
    let bad = child.encode().unwrap();
    let failure = denied(PolicyError::InvalidSignature);
    assert_eq!(apply(&mut set, &[&first, &bad]), failure);
    let reversed = apply(&mut set, &[&second, &first]);
    assert_eq!(reversed, Err(Error::Missing));
    let duplicate = apply(&mut set, &[&first, &second, &second]);
    assert_eq!(duplicate, Err(Error::Duplicate));
    assert_eq!(set.len(), 1);
    assert_eq!(set[&point(0)].output.amount, 50);
    let batch = [first.as_slice(), second.as_slice()];
    assert_eq!(snapshot(&set).validate(&batch), Ok(3));
    assert_eq!(set.len(), 1);
    assert_eq!(apply(&mut set, &batch), Ok(3));
    assert_eq!(set.len(), 1);
    assert!(!set.contains_key(&link));
    assert_eq!(set[&last].output.amount, 47);
}

#[test]
fn output_collision_does_not_overwrite_an_existing_coin() {
    let mut set = coins(&[50, 99]);
    let tx = signed(&set, &[0], &[25, 24]);
    let txid = tx.txid(NET).unwrap();
    let conflict = OutPoint { txid, index: 1 };
    let original = set.remove(&point(1)).unwrap();
    set.insert(conflict, original);
    let result = apply(&mut set, &[&tx.encode().unwrap()]);
    assert_eq!(result, Err(Error::Collision));
    assert_eq!(set.len(), 2);
    assert_eq!(set[&point(0)].output.amount, 50);
    assert_eq!(set[&conflict].output.amount, 99);
}
