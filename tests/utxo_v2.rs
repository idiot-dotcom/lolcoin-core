use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::v2::branches::Branch;
use lolcoin_core::mempool::v2::{Error as PoolError, Mempool};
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
    spend_on(NET, set, points, amounts, quorum)
}

fn spend_on(
    network: [u8; 32],
    set: &Utxos,
    points: &[OutPoint],
    amounts: &[u64],
    quorum: [usize; 2],
) -> Transaction {
    let outputs = amounts.iter().copied().map(output).collect();
    sign_outputs(network, set, points, outputs, quorum)
}

fn sign_outputs(
    network: [u8; 32],
    set: &Utxos,
    points: &[OutPoint],
    outputs: Vec<Output>,
    quorum: [usize; 2],
) -> Transaction {
    let mut sources = Vec::new();
    for &point in points {
        let previous = pay(&set[&point].output);
        sources.push(Source { point, previous });
    }
    let targets: Vec<_> = outputs.iter().map(pay).collect();
    let signing = Signing::new(network, &sources, &targets).unwrap();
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

fn family(set: &Utxos) -> (Vec<u8>, Vec<u8>, Utxos) {
    let tx = signed(set, &[0], &[49]);
    let link = OutPoint {
        txid: tx.txid(NET).unwrap(),
        index: 0,
    };
    let parent = tx.encode().unwrap();
    let mut after = coins(&[50, 50]);
    apply(&mut after, &[&parent]).unwrap();
    let child = spend(&after, &[link], &[30], [1, 2]);
    (parent, child.encode().unwrap(), after)
}

#[test]
fn pool_selects_parents_before_children_and_matches_apply() {
    let set = coins(&[50, 50]);
    let (parent, child, _) = family(&set);
    let mut pool = Mempool::new(snapshot(&set), 4096);
    let missing = PoolError::Invalid(Error::Missing);
    assert_eq!(pool.admit(&child), Err(missing));
    assert_eq!(pool.used_bytes(), 0);
    pool.admit(&parent).unwrap();
    pool.admit(&child).unwrap();
    let size = parent.len() + child.len();
    assert!(pool.select(parent.len() - 1).is_empty());
    assert_eq!(pool.select(size - 1), vec![parent.as_slice()]);
    let selected = pool.select(size);
    assert_eq!(selected, vec![parent.as_slice(), child.as_slice()]);
    assert_eq!(snapshot(&set).validate(&selected), Ok(20));
    let mut target = coins(&[50, 50]);
    assert_eq!(apply(&mut target, &selected), Ok(20));
    assert_eq!(target.len(), 2);
}

#[test]
fn pool_rejects_conflicts_and_alternate_signers_without_mutation() {
    let set = coins(&[50, 50]);
    let mut pool = Mempool::new(snapshot(&set), 4096);
    let first = signed(&set, &[0], &[49]).encode().unwrap();
    let other = spend(&set, &[point(0)], &[49], [1, 2]);
    let duplicate = other.encode().unwrap();
    let conflict = signed(&set, &[0], &[1]).encode().unwrap();
    pool.admit(&first).unwrap();
    assert_eq!(pool.admit(&duplicate), Err(PoolError::Duplicate));
    assert_eq!(pool.admit(&conflict), Err(PoolError::Conflict));
    let mut bad = signed(&set, &[1], &[2]);
    bad.inputs[0].proofs[0].signature[0] ^= 1;
    let result = pool.admit(&bad.encode().unwrap());
    let invalid = SignError::Policy(PolicyError::InvalidSignature);
    assert_eq!(result, Err(PoolError::Invalid(Error::Signing(invalid))));
    assert_eq!(pool.used_bytes(), first.len());
    assert_eq!(pool.select(4096), vec![first.as_slice()]);
    let valid = signed(&set, &[1], &[2]).encode().unwrap();
    pool.admit(&valid).unwrap();
    let order = vec![valid.as_slice(), first.as_slice()];
    assert_eq!(pool.select(4096), order);
}

#[test]
fn pool_eviction_protects_the_incoming_parent() {
    let set = coins(&[50, 50]);
    let (parent, child, _) = family(&set);
    let rival = signed(&set, &[1], &[48]).encode().unwrap();
    let size = parent.len() + rival.len();
    let mut pool = Mempool::new(snapshot(&set), size);
    pool.admit(&parent).unwrap();
    pool.admit(&rival).unwrap();
    pool.admit(&child).unwrap();
    assert_eq!(pool.admit(&rival), Err(PoolError::Full));
    let order = vec![parent.as_slice(), child.as_slice()];
    assert_eq!(pool.select(size), order);
    let mut single = Mempool::new(snapshot(&set), parent.len());
    single.admit(&parent).unwrap();
    assert_eq!(single.admit(&child), Err(PoolError::Full));
    assert_eq!(single.select(size), vec![parent.as_slice()]);
}

#[test]
fn pool_refresh_keeps_child_after_parent_confirmation() {
    let set = coins(&[50, 50]);
    let (parent, child, after) = family(&set);
    let mut pool = Mempool::new(snapshot(&set), 4096);
    let id = pool.admit(&parent).unwrap();
    pool.admit(&child).unwrap();
    let mut next = snapshot(&after);
    next.height = 102;
    assert_eq!(next.validate(&[&parent]), Err(Error::Missing));
    let removed = pool.refresh(next).unwrap();
    assert_eq!(removed, vec![(id, PoolError::Invalid(Error::Missing))]);
    assert_eq!(pool.select(4096), vec![child.as_slice()]);
    assert_eq!(pool.used_bytes(), child.len());
    let mut next = snapshot(&after);
    next.height = 102;
    assert_eq!(next.validate(&pool.select(4096)), Ok(19));
}

#[test]
fn pool_refresh_rechecks_mtp_and_rejects_network_changes() {
    let set = coins(&[50, 50]);
    let (parent, child, _) = family(&set);
    let mut pool = Mempool::new(snapshot(&set), 4096);
    let a = pool.admit(&parent).unwrap();
    let b = pool.admit(&child).unwrap();
    let mut foreign = snapshot(&set);
    foreign.network[0] ^= 1;
    assert_eq!(pool.refresh(foreign), Err(PoolError::Network));
    assert_eq!(pool.used_bytes(), parent.len() + child.len());
    let mut earlier = snapshot(&set);
    earlier.previous_mtp = 5999;
    let removed = pool.refresh(earlier).unwrap();
    let lock = SignError::Policy(PolicyError::TimeLocked);
    let locked = PoolError::Invalid(Error::Signing(lock));
    let missing = PoolError::Invalid(Error::Missing);
    assert_eq!(removed, vec![(a, locked), (b, missing)]);
    assert_eq!(pool.used_bytes(), 0);
    assert!(pool.select(4096).is_empty());
    pool.refresh(snapshot(&set)).unwrap();
    pool.admit(&parent).unwrap();
}

#[test]
fn pool_and_snapshot_reject_collisions_when_inputs_are_present() {
    let mut set = coins(&[50, 99]);
    let tx = signed(&set, &[0], &[49]);
    let bytes = tx.encode().unwrap();
    let txid = tx.txid(NET).unwrap();
    let conflict = OutPoint { txid, index: 0 };
    let existing = set.remove(&point(1)).unwrap();
    set.insert(conflict, existing);
    let view = snapshot(&set);
    assert_eq!(view.validate(&[&bytes]), Err(Error::Collision));
    let mut pool = Mempool::new(view, 4096);
    let collision = PoolError::Invalid(Error::Collision);
    assert_eq!(pool.admit(&bytes), Err(collision));
    assert_eq!(pool.used_bytes(), 0);
    let valid = signed(&set, &[0], &[48]).encode().unwrap();
    pool.admit(&valid).unwrap();
}

use lolcoin_core::devnet::v2::replay::{Checkpoint, ReplayError};
use lolcoin_core::devnet::v2::{Chain, Error as BlockError};
use lolcoin_core::BLOCK_SUBSIDY;

fn reward_block(chain: &mut Chain, height: u64) -> Vec<u8> {
    let time = height * 60;
    let block = chain
        .mine_candidate(time, &output(BLOCK_SUBSIDY), &[], 100_000)
        .unwrap();
    assert_eq!(chain.append_at(&block, time), Ok(0));
    block
}

fn extend(chain: &mut Chain, height: u64) {
    reward_block(chain, height);
}

#[test]
fn draft_header_is_rejected_by_v1_and_bad_frames_leave_genesis_intact() {
    let mut chain = Chain::new().unwrap();
    let genesis = chain.tip().clone();
    let mut block = chain
        .mine_candidate(60, &output(BLOCK_SUBSIDY), &[], 100_000)
        .unwrap();
    let mut v1 = lolcoin_core::devnet::Chain::new().unwrap();
    assert!(v1.append_at(&block, 60).is_err());
    assert_eq!(v1.height(), 0);
    block[84..88].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(chain.append_at(&block, 60), Err(BlockError::Size));
    assert_eq!(chain.tip(), &genesis);
    assert!(chain.snapshot().coins.is_empty());
}

fn payment(chain: &Chain, source: OutPoint) -> Vec<u8> {
    let view = chain.snapshot();
    let amounts = [BLOCK_SUBSIDY - 7];
    spend_on(view.network, view.coins, &[source], &amounts, [0, 2])
        .encode()
        .unwrap()
}

#[test]
fn pool_to_block_checks_previous_mtp_reward_and_atomicity() {
    let mut chain = Chain::new().unwrap();
    extend(&mut chain, 1);
    let source = *chain.snapshot().coins.keys().next().unwrap();
    for height in 2..=100 {
        extend(&mut chain, height);
    }
    let tx = payment(&chain, source);
    let payout = output(BLOCK_SUBSIDY + 7);
    let early = chain
        .mine_candidate(6060, &payout, &[&tx], 100_000)
        .unwrap();
    let locked = Error::Signing(SignError::Policy(PolicyError::TimeLocked));
    assert_eq!(
        chain.append_at(&early, 6060),
        Err(BlockError::Batch(locked))
    );
    for height in 101..=105 {
        extend(&mut chain, height);
    }
    assert_eq!(chain.snapshot().previous_mtp, 6000);
    let tip = chain.tip().clone();
    let mut pool = Mempool::new(chain.snapshot(), BLOCK_LIMIT);
    pool.admit(&tx).unwrap();
    let selected = pool.select(BLOCK_LIMIT - 1024);
    let excess = output(BLOCK_SUBSIDY + 8);
    let bad = chain
        .mine_candidate(6360, &excess, &selected, 100_000)
        .unwrap();
    let good = chain
        .mine_candidate(6360, &payout, &selected, 100_000)
        .unwrap();
    drop(pool);
    let mut corrupted = good.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    assert_eq!(chain.append_at(&corrupted, 6360), Err(BlockError::Root));
    assert_eq!(chain.append_at(&bad, 6360), Err(BlockError::Reward));
    assert_eq!(chain.tip(), &tip);
    assert_eq!(chain.snapshot().coins.len(), 105);
    assert!(chain.snapshot().coins.contains_key(&source));
    assert_eq!(chain.append_at(&good, 6360), Ok(7));
    let coins = chain.snapshot().coins;
    assert!(!coins.contains_key(&source));
    let total: u128 = coins.values().map(|c| u128::from(c.output.amount)).sum();
    assert_eq!(total, 106 * u128::from(BLOCK_SUBSIDY));
    assert!(chain.append_at(&good, 6360).is_err());
}

#[test]
fn draft_thousand_blocks_preserve_issuance() {
    let mut chain = Chain::new().unwrap();
    for height in 1..=1000 {
        extend(&mut chain, height);
    }
    let coins = chain.snapshot().coins;
    assert_eq!(coins.len(), 1000);
    assert!(coins.values().all(|c| c.output.amount == BLOCK_SUBSIDY));
}

#[test]
#[ignore = "release load test in Rust CI"]
fn signed_v2_load() {
    let mut chain = Chain::new().unwrap();
    let mut archive = Vec::new();
    for height in 1..=109 {
        record(&mut archive, &reward_block(&mut chain, height));
    }
    // Reuse ten independent outputs, paying one atomic unit per transfer.
    let mut points: Vec<_> = chain
        .snapshot()
        .coins
        .iter()
        .filter(|(_, coin)| coin.height <= 10)
        .map(|(point, _)| *point)
        .collect();
    assert_eq!(points.len(), 10);
    let payout = output(BLOCK_SUBSIDY + 10);
    let start = std::time::Instant::now();
    for round in 1..=1000 {
        let view = chain.snapshot();
        let mut pool = Mempool::new(chain.snapshot(), BLOCK_LIMIT);
        let mut next = Vec::new();
        for point in &points {
            let amounts = [BLOCK_SUBSIDY - round];
            let tx = spend_on(view.network, view.coins, &[*point], &amounts, [0, 2]);
            let bytes = tx.encode().unwrap();
            let txid = pool.admit(&bytes).unwrap();
            next.push(OutPoint { txid, index: 0 });
        }
        let batch = pool.select(BLOCK_LIMIT - 1024);
        assert_eq!(batch.len(), 10);
        let time = (109 + round) * 60;
        let block = chain
            .mine_candidate(time, &payout, &batch, 100_000)
            .unwrap();
        drop(pool);
        assert_eq!(chain.append_at(&block, time), Ok(10));
        record(&mut archive, &block);
        let coins = chain.snapshot().coins;
        for point in &points {
            assert!(!coins.contains_key(point));
        }
        for point in &next {
            assert_eq!(coins[point].output.amount, BLOCK_SUBSIDY - round);
        }
        points = next;
    }
    let coins = chain.snapshot().coins;
    assert_eq!(coins.len(), 1109);
    let units: u128 = coins.values().map(|c| u128::from(c.output.amount)).sum();
    assert_eq!(units, 1109 * u128::from(BLOCK_SUBSIDY));
    let elapsed = start.elapsed();
    eprintln!("v2 height=1109 tx=10000 proofs=20000 units={units} elapsed={elapsed:?}");
    let start = std::time::Instant::now();
    let restored = Chain::replay(&archive[..], chain.checkpoint(), 1109 * 60).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(restored.checkpoint(), chain.checkpoint());
    assert_eq!(inventory(&restored), inventory(&chain));
    eprintln!("v2 replay bytes={} elapsed={elapsed:?}", archive.len());
}

fn mature_chain() -> (Chain, OutPoint) {
    let mut chain = Chain::new().unwrap();
    extend(&mut chain, 1);
    let first = *chain.snapshot().coins.keys().next().unwrap();
    for height in 2..=105 {
        extend(&mut chain, height);
    }
    (chain, first)
}

// Compare all consensus-relevant coin fields, including locks and signer order.
type CoinRecord = (OutPoint, u64, bool, u64, Vec<u8>);

fn inventory(chain: &Chain) -> Vec<CoinRecord> {
    let mut rows = Vec::new();
    for (&point, coin) in chain.snapshot().coins {
        let amount = coin.output.amount;
        let policy = coin.output.condition.encode();
        rows.push((point, coin.height, coin.coinbase, amount, policy));
    }
    rows
}

#[test]
fn dependent_block_rolls_back_on_late_failure_and_accepts_retry() {
    let (mut chain, source) = mature_chain();
    let before = inventory(&chain);
    let tip = chain.tip().clone();
    let view = chain.snapshot();
    let net = view.network;
    let parent = payment(&chain, source);
    let tx = Transaction::decode(&parent).unwrap();
    let link = OutPoint {
        txid: tx.txid(net).unwrap(),
        index: 0,
    };
    let coin = Coin {
        output: tx.outputs.into_iter().next().unwrap(),
        height: view.height,
        coinbase: false,
    };
    let pending = Utxos::from([(link, coin)]);
    let mut tx = spend_on(net, &pending, &[link], &[BLOCK_SUBSIDY - 12], [1, 2]);
    let final_point = OutPoint {
        txid: tx.txid(net).unwrap(),
        index: 0,
    };
    let child = tx.encode().unwrap();
    tx.inputs[0].proofs[1].signature[0] ^= 1;
    let invalid = tx.encode().unwrap();
    let payout = output(BLOCK_SUBSIDY + 12);
    let signature = SignError::Policy(PolicyError::InvalidSignature);

    // Re-mine each case so the Merkle check succeeds before the batch fails.
    let cases = [
        ([&child, &parent], Error::Missing),
        ([&parent, &parent], Error::Duplicate),
        ([&parent, &invalid], Error::Signing(signature)),
    ];
    for ([first, second], error) in cases {
        let batch = [first.as_slice(), second.as_slice()];
        let block = chain
            .mine_candidate(6360, &payout, &batch, 100_000)
            .unwrap();
        let result = chain.append_at(&block, 6360);
        assert_eq!(result, Err(BlockError::Batch(error)));
        assert_eq!(chain.tip(), &tip);
        assert_eq!(inventory(&chain), before);
    }

    let mut pool = Mempool::new(chain.snapshot(), BLOCK_LIMIT);
    pool.admit(&parent).unwrap();
    pool.admit(&child).unwrap();
    let selected = pool.select(BLOCK_LIMIT - 1024);
    assert_eq!(selected, vec![parent.as_slice(), child.as_slice()]);
    let block = chain
        .mine_candidate(6360, &payout, &selected, 100_000)
        .unwrap();
    drop(pool);
    #[cfg(target_os = "linux")]
    compare_reference_block(final_point.txid, &block);
    assert_eq!(chain.append_at(&block, 6360), Ok(12));
    let coins = chain.snapshot().coins;
    assert!(!coins.contains_key(&source));
    assert!(!coins.contains_key(&link));
    assert_eq!(coins[&final_point].output.amount, BLOCK_SUBSIDY - 12);
    let total: u128 = coins.values().map(|c| u128::from(c.output.amount)).sum();
    assert_eq!(total, 106 * u128::from(BLOCK_SUBSIDY));
}

fn large_payment(chain: &Chain, source: OutPoint, three: usize, two: usize) -> Vec<u8> {
    let keys = signers().map(|k| k.verifying_key().to_bytes());
    let mut outputs = Vec::with_capacity(three + two);
    for i in 0..three + two {
        let condition = Condition::new(&Policy {
            keys: if i < three { &keys } else { &keys[..2] },
            threshold: 2,
            locks: Locks::default(),
        })
        .unwrap();
        outputs.push(Output {
            amount: 1,
            condition,
        });
    }
    let change = BLOCK_SUBSIDY - outputs.len() as u64;
    outputs[0].amount += change;
    let view = chain.snapshot();
    sign_outputs(view.network, view.coins, &[source], outputs, [0, 2])
        .encode()
        .unwrap()
}

#[test]
#[ignore = "release boundary test in Rust CI"]
fn signed_v2_block_size_boundary() {
    // 408 fixed bytes including both frame lengths and two proofs.
    // Three-key outputs cost 127 bytes, two-key outputs cost 95.
    for (size, three, two) in [
        (999_999, 7793, 104),
        (1_000_000, 7796, 100),
        (1_000_001, 7799, 96),
    ] {
        let (mut chain, source) = mature_chain();
        let tx = large_payment(&chain, source, three, two);
        let payout = output(BLOCK_SUBSIDY);
        let mut prefix = chain.mine_candidate(6360, &payout, &[], 100_000).unwrap();
        assert_eq!(prefix.len() + 4 + tx.len(), size);
        let candidate = chain.mine_candidate(6360, &payout, &[&tx], 100_000);
        if size > BLOCK_LIMIT {
            assert_eq!(candidate, Err(BlockError::Size));
            let before = inventory(&chain);
            let tip = chain.tip().clone();
            // Incoming blocks must fail on size before even checking the root.
            prefix.extend((tx.len() as u32).to_be_bytes());
            prefix.extend(tx);
            let error = BlockError::Header(lolcoin_core::devnet::Error::Size);
            assert_eq!(chain.append_at(&prefix, 6360), Err(error));
            assert_eq!(chain.tip(), &tip);
            assert_eq!(inventory(&chain), before);
        } else {
            let block = candidate.unwrap();
            assert_eq!(block.len(), size);
            assert_eq!(chain.append_at(&block, 6360), Ok(0));
            let coins = chain.snapshot().coins;
            assert!(!coins.contains_key(&source));
            assert_eq!(coins.len(), 105 + three + two);
            let sum: u128 = coins.values().map(|c| u128::from(c.output.amount)).sum();
            assert_eq!(sum, 106 * u128::from(BLOCK_SUBSIDY));
        }
        eprintln!("v2 bytes={size} outputs={}", three + two);
    }
}

#[cfg(target_os = "linux")]
fn compare_reference_block(final_id: [u8; 32], block: &[u8]) {
    let reference = std::process::Command::new("python3")
        .arg("tests/block_v2_vectors.py")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&reference.stderr);
    assert!(reference.status.success(), "{errors}");
    let bytes = reference.stdout.as_slice();
    assert_eq!(bytes.len(), 32 + block.len());
    assert_eq!(&bytes[..32], &final_id);
    assert_eq!(&bytes[32..], block);
}

#[test]
fn foreign_signature_is_rejected_without_reserving_the_local_input() {
    let (mut chain, source) = mature_chain();
    let before = inventory(&chain);
    let tip = chain.tip().clone();
    let view = chain.snapshot();
    let other = lolcoin_core::devnet::v2::NETWORK_ID;
    assert_ne!(other, view.network);

    // Keep the outpoint and the amounts identical to isolate the signing domain.
    let amounts = [BLOCK_SUBSIDY - 7];
    let tx = spend_on(other, view.coins, &[source], &amounts, [0, 2]);
    let foreign = tx.encode().unwrap();
    let local = payment(&chain, source);
    let local_id = tx.txid(view.network).unwrap();
    assert_ne!(local_id, tx.txid(other).unwrap());
    let other_view = Snapshot {
        network: other,
        ..chain.snapshot()
    };
    assert_eq!(other_view.validate(&[&foreign]), Ok(7));
    let invalid = denied(PolicyError::InvalidSignature);
    assert_eq!(view.validate(&[&foreign]), invalid);
    assert_eq!(other_view.validate(&[&local]), invalid);

    let mut pool = Mempool::new(chain.snapshot(), BLOCK_LIMIT);
    let reason = SignError::Policy(PolicyError::InvalidSignature);
    let rejected = PoolError::Invalid(Error::Signing(reason));
    assert_eq!(pool.admit(&foreign), Err(rejected));
    assert_eq!(pool.used_bytes(), 0);
    assert_eq!(pool.admit(&local), Ok(local_id));
    drop(pool);

    // Rebuild the Merkle root and PoW locally. Only the signature is foreign.
    let payout = output(BLOCK_SUBSIDY + 7);
    let block = chain
        .mine_candidate(6360, &payout, &[&foreign], 100_000)
        .unwrap();
    let result = chain.append_at(&block, 6360);
    assert_eq!(result, invalid.map_err(BlockError::Batch));
    assert_eq!(chain.tip(), &tip);
    assert_eq!(inventory(&chain), before);

    let retry = chain
        .mine_candidate(6360, &payout, &[&local], 100_000)
        .unwrap();
    assert_eq!(chain.append_at(&retry, 6360), Ok(7));
    assert!(!chain.snapshot().coins.contains_key(&source));
}

fn record(archive: &mut Vec<u8>, block: &[u8]) {
    archive.extend((block.len() as u32).to_be_bytes());
    archive.extend(block);
}

#[test]
fn replay_rejects_wrong_network_tip_lengths_and_read_errors() {
    let chain = Chain::new().unwrap();
    let genesis = chain.checkpoint();
    let empty = Chain::replay(&[][..], genesis, 0).unwrap();
    assert_eq!(empty.checkpoint(), genesis);
    let mut wrong = genesis;
    wrong.network[0] ^= 1;
    let result = Chain::replay(&[][..], wrong, 0);
    assert!(matches!(result, Err(ReplayError::Network)));
    wrong = genesis;
    wrong.tip[0] ^= 1;
    let result = Chain::replay(&[][..], wrong, 0);
    assert!(matches!(result, Err(ReplayError::Tip)));

    let mut expected = genesis;
    expected.height = 1;
    for size in [0, 83, 1_000_001, u32::MAX] {
        let result = Chain::replay(&size.to_be_bytes()[..], expected, 60);
        let error = result.err().unwrap();
        let ReplayError::Size { height, bytes } = error else {
            panic!("expected size rejection before reading block bytes");
        };
        assert_eq!((height, bytes), (1, size as usize));
    }

    // A reader failure during the final EOF probe must not count as clean EOF.
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("read failure"))
        }
    }
    let result = Chain::replay(Broken, genesis, 0);
    let error = result.err().unwrap();
    assert!(matches!(error, ReplayError::Read { height: 1, .. }));
}

#[test]
fn replay_rejects_incomplete_corrupt_and_extra_records() {
    let mut chain = Chain::new().unwrap();
    let mut data = Vec::new();
    record(&mut data, &reward_block(&mut chain, 1));
    let end = data.len();
    record(&mut data, &reward_block(&mut chain, 2));
    let expected = chain.checkpoint();
    for cut in [end, end + 3, data.len() - 1] {
        let result = Chain::replay(&data[..cut], expected, 120);
        let error = result.err().unwrap();
        let ReplayError::Read { height, source } = error else {
            panic!("expected an incomplete second record");
        };
        assert_eq!(height, 2);
        assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    }
    data.push(0);
    let result = Chain::replay(&data[..], expected, 120);
    assert!(matches!(result, Err(ReplayError::Trailing)));
    data.pop();
    *data.last_mut().unwrap() ^= 1;
    let result = Chain::replay(&data[..], expected, 120);
    let error = result.err().unwrap();
    let ReplayError::Invalid { height, source } = error else {
        panic!("expected invalid block");
    };
    assert_eq!(height, 2);
    assert_eq!(source, BlockError::Root);
}

#[test]
fn replay_in_fresh_process() {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    const CHILD: &str = "LOLCOIN_REPLAY_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let mut input = std::io::stdin().lock();
        let mut tip = [0; 32];
        input.read_exact(&mut tip).unwrap();
        let expected = Checkpoint {
            network: Chain::new().unwrap().snapshot().network,
            height: 106,
            tip,
        };
        let mut restored = Chain::replay(input, expected, 6360).unwrap();
        let view = restored.snapshot();
        assert_eq!(view.coins.len(), 106);
        let total: u128 = view
            .coins
            .values()
            .map(|c| u128::from(c.output.amount))
            .sum();
        assert_eq!(total, 106 * u128::from(BLOCK_SUBSIDY));
        extend(&mut restored, 107);
        assert_eq!(restored.checkpoint().height, 107);
        println!("replay accepted height 107");
        return;
    }

    let mut chain = Chain::new().unwrap();
    let mut data = Vec::new();
    record(&mut data, &reward_block(&mut chain, 1));
    let first = *chain.snapshot().coins.keys().next().unwrap();
    for height in 2..=105 {
        record(&mut data, &reward_block(&mut chain, height));
    }
    let tx = payment(&chain, first);
    let payout = output(BLOCK_SUBSIDY + 7);
    let block = chain
        .mine_candidate(6360, &payout, &[&tx], 100_000)
        .unwrap();
    assert_eq!(chain.append_at(&block, 6360), Ok(7));
    record(&mut data, &block);
    let tip = chain.checkpoint().tip;
    drop(chain);

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "replay_in_fresh_process", "--nocapture"])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(&tip).unwrap();
    pipe.write_all(&data).unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{log}");
    assert!(log.contains("replay accepted height 107"), "{log}");
}

#[test]
fn disk_replay_after_writer_termination() {
    use std::fs::{self, File};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Command, Stdio};

    const CHILD: &str = "LOLCOIN_TEST_ARCHIVE_DIR";
    const READY: &str = "archive writer ready";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = std::path::PathBuf::from(dir);
        let mut chain = Chain::new().unwrap();
        let mut data = Vec::new();
        record(&mut data, &reward_block(&mut chain, 1));
        let mut stable = File::create_new(dir.join("stable")).unwrap();
        stable.write_all(&data).unwrap();
        stable.sync_all().unwrap();

        // Stop halfway through the next block while both files are still open.
        let mut staging = File::create_new(dir.join("staging")).unwrap();
        staging.write_all(&data).unwrap();
        data.clear();
        record(&mut data, &reward_block(&mut chain, 2));
        staging.write_all(&data[..data.len() / 2]).unwrap();
        staging.sync_all().unwrap();
        println!("{READY}");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read_exact(&mut [0]);
        panic!("writer should have been terminated");
    }

    let name = format!("lolcoin-replay-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    fs::create_dir(&dir).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg("disk_replay_after_writer_termination")
        .arg("--nocapture")
        .env(CHILD, &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let reader = BufReader::new(child.stdout.take().unwrap());
    let ready = reader.lines().any(|line| line.unwrap().contains(READY));
    assert!(ready);
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());

    // Obtain the expected tips independently from the deterministic fixture.
    let mut expected = Chain::new().unwrap();
    extend(&mut expected, 1);
    let stable = File::open(dir.join("stable")).unwrap();
    let recovered = Chain::replay(stable, expected.checkpoint(), 120).unwrap();
    assert_eq!(inventory(&recovered), inventory(&expected));
    extend(&mut expected, 2);
    let staging = File::open(dir.join("staging")).unwrap();
    let result = Chain::replay(staging, expected.checkpoint(), 120);
    let error = result.err().unwrap();
    let ReplayError::Read { height, source } = error else {
        panic!("expected a truncated second block");
    };
    assert_eq!(height, 2);
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    fs::remove_file(dir.join("staging")).unwrap();
    fs::remove_file(dir.join("stable")).unwrap();
    fs::remove_dir(dir).unwrap();
}

fn branch_block(branch: &Branch, time: u64, tx: Option<&[u8]>) -> Vec<u8> {
    let fees = if tx.is_some() { 7 } else { 0 };
    let reward = output(BLOCK_SUBSIDY + fees);
    branch
        .chain()
        .mine_candidate(time, &reward, tx.as_slice(), 100_000)
        .unwrap()
}

#[test]
fn equal_work_keeps_both_tips_and_invalid_blocks_get_no_credit() {
    use std::cmp::Ordering;

    let mut left = Branch::new().unwrap();
    let mut right = Branch::new().unwrap();
    assert_eq!(left.work().bits(), 0);
    let a = branch_block(&left, 60, None);
    let b = branch_block(&right, 61, None);
    right.append_at(&b, 61).unwrap();
    left.append_at(&a, 61).unwrap();
    let result = left.compare(&right);
    assert_eq!(result.common_height, 0);
    assert_eq!(result.work_order, Ordering::Equal);
    assert_ne!(left.chain().tip(), right.chain().tip());

    let previous = left.chain().checkpoint();
    let before = inventory(left.chain());
    let reward = output(BLOCK_SUBSIDY + 1);
    let bad = left.chain().mine_candidate(120, &reward, &[], 100_000);
    let result = left.append_at(&bad.unwrap(), 120);
    assert_eq!(result, Err(BlockError::Reward));
    let next = branch_block(&right, 121, None);
    assert!(left.append_at(&next, 121).is_err());
    assert_eq!(left.chain().checkpoint(), previous);
    assert_eq!(inventory(left.chain()), before);
    assert_eq!(left.work(), right.work());
    right.append_at(&next, 121).unwrap();
    assert_eq!(left.compare(&right).work_order, Ordering::Less);
}

#[test]
fn shorter_branch_has_more_work_and_independent_spend_history() {
    use lolcoin_core::devnet::v2::branches::simulation::{Outcome, Simulation};
    use num_bigint::BigUint;
    use std::cmp::Ordering;

    let mut slow = Branch::new().unwrap();
    let mut fast = Branch::new().unwrap();
    let mut archive = Vec::new();
    let mut left = Vec::new();
    let mut right = Vec::new();
    for height in 1..=105 {
        let time = height * 60;
        let block = branch_block(&slow, time, None);
        slow.append_at(&block, time).unwrap();
        fast.append_at(&block, time).unwrap();
        record(&mut archive, &block);
        left.push(block.clone());
        right.push(block);
    }
    assert_eq!(slow.compare(&fast).common_height, 105);
    let coins = slow.chain().snapshot().coins;
    let first = *coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    let second = *coins.iter().find(|(_, c)| c.height == 2).unwrap().0;
    let spend_first = payment(slow.chain(), first);
    let spend_second = payment(fast.chain(), second);
    for step in 1..=21 {
        let time = 6300 + step * 60;
        let tx = (step == 1).then_some(spend_first.as_slice());
        let block = branch_block(&slow, time, tx);
        slow.append_at(&block, time).unwrap();
        left.push(block);
    }

    // Independent integer vectors for 1-second spacing after the common prefix.
    let increments: [u32; 20] = [
        256, 258, 261, 264, 267, 270, 274, 277, 280, 283, 286, 290, 293, 296, 300, 303, 307, 310,
        314, 317,
    ];
    for (i, increment) in increments.into_iter().enumerate() {
        let time = 6301 + i as u64;
        let tx = (i == 0).then_some(spend_second.as_slice());
        let block = branch_block(&fast, time, tx);
        let before = fast.work().clone();
        fast.append_at(&block, time).unwrap();
        assert_eq!(fast.work() - &before, BigUint::from(increment));
        record(&mut archive, &block);
        right.push(block);
    }
    assert_eq!(slow.work(), &BigUint::from(32_256u32));
    assert_eq!(fast.work(), &BigUint::from(32_586u32));
    let fork = slow.compare(&fast);
    assert_eq!(fork.common_height, 105);
    assert_eq!((fork.left_blocks, fork.right_blocks), (21, 20));
    assert_eq!(fork.work_order, Ordering::Less);
    assert_eq!(fast.compare(&slow).work_order, Ordering::Greater);
    let old = slow.chain().snapshot();
    let new = fast.chain().snapshot();
    assert_eq!((old.previous_mtp, new.previous_mtp), (7260, 6315));
    assert!(!old.coins.contains_key(&first));
    assert!(old.coins.contains_key(&second));
    assert!(new.coins.contains_key(&first));
    assert!(!new.coins.contains_key(&second));
    let expected = fast.chain().checkpoint();
    let replay = Chain::replay(&archive[..], expected, 7560).unwrap();
    assert_eq!(inventory(&replay), inventory(fast.chain()));

    // Simulate revalidation on a different tip without changing either branch.
    let mut pool = Mempool::new(old, BLOCK_LIMIT);
    let id = pool.admit(&spend_second).unwrap();
    let removed = pool.refresh(new).unwrap();
    let missing = PoolError::Invalid(Error::Missing);
    assert_eq!(removed, vec![(id, missing)]);
    assert_eq!(pool.used_bytes(), 0);
    pool.admit(&spend_first).unwrap();

    let parent = Transaction::decode(&spend_first).unwrap();
    let link = OutPoint {
        txid: parent.txid(slow.chain().snapshot().network).unwrap(),
        index: 0,
    };
    let child = payment(slow.chain(), link);
    let mut sim = Simulation::new(left.iter().map(Vec::as_slice), 7560, BLOCK_LIMIT).unwrap();
    assert!(sim.enqueue(&[&child, &child]).is_err());
    assert!(sim.pending().is_empty());
    sim.enqueue(&[&child, &spend_second]).unwrap();
    let pending = sim.pending().to_vec();

    // The candidate already leads before its invalid final block.
    let mut invalid = branch_block(&fast, 6361, None);
    *invalid.last_mut().unwrap() ^= 1;
    let bad = right.iter().map(Vec::as_slice).chain([invalid.as_slice()]);
    assert_eq!(sim.consider(bad, 7560), Err(BlockError::Root));
    assert_eq!(sim.active().chain().checkpoint(), slow.chain().checkpoint());
    assert_eq!(inventory(sim.active().chain()), inventory(slow.chain()));
    assert_eq!(sim.pending(), pending);

    let result = sim.consider(right.iter().map(Vec::as_slice), 7560);
    assert_eq!(result, Ok(Outcome::Switched(fork)));
    assert_eq!(sim.active().chain().checkpoint(), expected);
    assert_eq!(inventory(sim.active().chain()), inventory(&replay));
    let restored = [spend_first, child.clone()];
    assert_eq!(sim.pending(), restored);
    let result = sim.consider(left.iter().map(Vec::as_slice), 7560);
    assert_eq!(result, Ok(Outcome::Lighter));
    assert_eq!(sim.pending(), restored);

    // Switch back when the original branch overtakes the shorter one.
    for time in [7620, 7680] {
        let block = branch_block(&slow, time, None);
        slow.append_at(&block, time).unwrap();
        left.push(block);
    }
    let result = sim.consider(left.iter().map(Vec::as_slice), 7680);
    assert_eq!(result, Ok(Outcome::Switched(fast.compare(&slow))));
    assert_eq!(sim.active().chain().checkpoint(), slow.chain().checkpoint());
    assert_eq!(inventory(sim.active().chain()), inventory(slow.chain()));
    assert_eq!(sim.pending(), &[spend_second, child]);
}
