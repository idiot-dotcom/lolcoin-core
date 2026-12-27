use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::v2::branches::simulation::Outcome;
use lolcoin_core::devnet::v2::Chain;
use lolcoin_core::policy::{Locks, Policy, Proof};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Input as Source, Output as Pay, Signing};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::wire_v2::{Input, Output, Transaction};
use lolcoin_core::BLOCK_SUBSIDY;
use lolcoin_storage::{Error, JournaledStore, Recovery, Store};
use rocksdb::{Options, DB};
use std::time::{Duration, Instant};

fn payout(amount: u64) -> Output {
    let key = SigningKey::from_bytes(&[5; 32]).verifying_key().to_bytes();
    let condition = Condition::new(&Policy {
        keys: &[key],
        threshold: 1,
        locks: Locks::default(),
    })
    .unwrap();
    Output { amount, condition }
}

fn spend(net: [u8; 32], point: OutPoint, amount: u64) -> (OutPoint, Vec<u8>) {
    let output = payout(amount - 1);
    let condition = &output.condition;
    let previous = Pay { amount, condition };
    let inputs = [Source { point, previous }];
    let outputs = [Pay {
        amount: output.amount,
        condition,
    }];
    let signing = Signing::new(net, &inputs, &outputs).unwrap();
    let message = signing.message(0).unwrap();
    let signature = SigningKey::from_bytes(&[5; 32]).sign(&message).to_bytes();
    let proofs = vec![Proof {
        index: 0,
        signature,
    }];
    let tx = Transaction {
        inputs: vec![Input { point, proofs }],
        outputs: vec![output],
    };
    let txid = tx.txid(net).unwrap();
    (OutPoint { txid, index: 0 }, tx.encode().unwrap())
}

fn candidate(chain: &Chain) -> Vec<u8> {
    let time = chain.snapshot().height * 60;
    let reward = payout(BLOCK_SUBSIDY);
    chain.mine_candidate(time, &reward, &[], 100_000).unwrap()
}

#[test]
fn refused_commit_does_not_publish_a_block() {
    let mut chain = Chain::new().unwrap();
    let before = chain.checkpoint();
    let block = candidate(&chain);
    let error = Error::ReopenRequired;
    let rejected = chain.append_with(&block, 60, |_| Err(error));
    assert!(matches!(rejected, Err(Error::ReopenRequired)));
    assert_eq!(chain.checkpoint(), before);
    assert!(chain.snapshot().coins.is_empty());
    assert_eq!(chain.append_at(&block, 60), Ok(0));
}

#[test]
fn reject_wrong_schema_missing_index_and_stale_coin() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    assert!(Store::create(root.path()).is_err());
    let mut store = Store::create(&path).unwrap();
    let genesis = store.chain().checkpoint();
    let block = candidate(store.chain());
    assert!(store.append_at(&[], 60).is_err());
    assert_eq!(store.append_at(&block, 60).unwrap(), 0);
    let expected = store.chain().checkpoint();
    drop(store);
    assert!(Store::open(&path, genesis, 60).is_err());

    let db = DB::open(&Options::default(), &path).unwrap();
    db.put(b"u-extra", b"stale").unwrap();
    drop(db);
    assert!(Store::open(&path, expected, 60).is_err());
    let db = DB::open(&Options::default(), &path).unwrap();
    db.delete(b"u-extra").unwrap();
    db.delete(b"i\0\0\0\0\0\0\0\x01").unwrap();
    drop(db);
    assert!(Store::open(&path, expected, 60).is_err());
    let db = DB::open(&Options::default(), &path).unwrap();
    db.put(b"i\0\0\0\0\0\0\0\x01", expected.tip).unwrap();
    db.put(b"schema", b"unknown").unwrap();
    drop(db);
    assert!(Store::open(&path, expected, 60).is_err());
}

#[test]
fn acknowledged_block_recovers_without_destructors() {
    const CHILD: &str = "LOLCOIN_TEST_NEW_DB";
    if let Some(path) = std::env::var_os(CHILD) {
        let mut store = Store::create(std::path::Path::new(&path)).unwrap();
        let block = candidate(store.chain());
        store.append_at(&block, 60).unwrap();
        std::process::exit(73);
    }

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg("acknowledged_block_recovers_without_destructors")
        .env(CHILD, &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let mut reference = Chain::new().unwrap();
    let block = candidate(&reference);
    reference.append_at(&block, 60).unwrap();
    let mut store = Store::open(&path, reference.checkpoint(), 60).unwrap();
    let second = candidate(store.chain());
    store.append_at(&second, 120).unwrap();
    assert_eq!(store.chain().checkpoint().height, 2);
}

fn timed_append(samples: &mut Vec<Duration>, append: impl FnOnce() -> Result<u128, Error>) {
    let start = Instant::now();
    let fees = append().unwrap();
    samples.push(start.elapsed());
    assert_eq!(fees, 10);
}

fn report(mode: &str, mut samples: Vec<Duration>, reopen: Duration, bytes: u64) {
    assert_eq!(samples.len(), 1000);
    samples.sort_unstable();
    let total: Duration = samples.iter().sum();
    let p50 = samples[499];
    let p95 = samples[949];
    eprintln!("mode={mode} blocks=1000 tx=10000 total={total:?} p50={p50:?} p95={p95:?}");
    eprintln!("mode={mode} height=1109 reopen={reopen:?} bytes={bytes}");
}

fn directory_bytes(path: &std::path::Path) -> u64 {
    std::fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum()
}

#[test]
fn reopen_ten_thousand_dependent_spends() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let mut store = Store::create(&path).unwrap();
    let tracked = root.path().join("tracked");
    let mut journal = JournaledStore::create(&tracked).unwrap();
    let mut plain_times = Vec::new();
    let mut journal_times = Vec::new();
    let mut intent = Duration::ZERO;
    let mut main = Duration::ZERO;
    let mut confirm = Duration::ZERO;
    let mut reference = Chain::new().unwrap();
    let net = reference.snapshot().network;
    for height in 1..=109 {
        let block = candidate(&reference);
        reference.append_at(&block, height * 60).unwrap();
        store.append_at(&block, height * 60).unwrap();
        journal.append_at(&block, height * 60).unwrap();
    }
    let coins = reference.snapshot().coins;
    let mut point = *coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    let reward = payout(BLOCK_SUBSIDY + 10);
    let mut amount = BLOCK_SUBSIDY;
    for height in 110u64..=1109 {
        let mut transfers = Vec::new();
        for _ in 0..10 {
            let (next, bytes) = spend(net, point, amount);
            transfers.push(bytes);
            point = next;
            amount -= 1;
        }
        let batch: Vec<_> = transfers.iter().map(Vec::as_slice).collect();
        let time = height * 60;
        let block = reference
            .mine_candidate(time, &reward, &batch, 100_000)
            .unwrap();
        assert_eq!(reference.append_at(&block, time), Ok(10));
        // Alternate first writer. Block generation is outside both timings.
        let plain = || store.append_at(&block, time);
        let tracked = || {
            let (fee, times) = journal.append_timed(&block, time)?;
            intent += times.intent;
            main += times.main;
            confirm += times.confirm;
            Ok(fee)
        };
        if height.is_multiple_of(2) {
            timed_append(&mut plain_times, plain);
            timed_append(&mut journal_times, tracked);
        } else {
            timed_append(&mut journal_times, tracked);
            timed_append(&mut plain_times, plain);
        }
    }
    let expected = reference.checkpoint();
    assert_eq!(store.chain().checkpoint(), expected);
    assert_eq!(journal.chain().checkpoint(), expected);
    drop(store);
    drop(journal);
    let start = Instant::now();
    let reopened = Store::open(&path, expected, 1109 * 60).unwrap();
    let elapsed = start.elapsed();
    let view = reopened.chain().snapshot();
    assert_eq!(view.previous_mtp, reference.snapshot().previous_mtp);
    assert_eq!(view.coins[&point].output.amount, BLOCK_SUBSIDY - 10_000);
    assert_eq!(view.coins.len(), 1109);
    let total: u128 = view
        .coins
        .values()
        .map(|c| u128::from(c.output.amount))
        .sum();
    assert_eq!(total, 1109 * u128::from(BLOCK_SUBSIDY));
    report("plain", plain_times, elapsed, directory_bytes(&path));

    let start = Instant::now();
    let (restored, outcome) = JournaledStore::open(&tracked, 1109 * 60).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(outcome, Recovery::Clean);
    assert_eq!(restored.chain().checkpoint(), expected);
    let actual = restored.chain().snapshot();
    assert_eq!(actual.previous_mtp, view.previous_mtp);
    assert_eq!(actual.coins.len(), view.coins.len());
    for (point, coin) in view.coins {
        let saved = &actual.coins[point];
        assert_eq!(saved.height, coin.height);
        assert_eq!(saved.coinbase, coin.coinbase);
        assert_eq!(saved.output.amount, coin.output.amount);
        let condition = coin.output.condition.encode();
        assert_eq!(saved.output.condition.encode(), condition);
    }
    let main_bytes = directory_bytes(&tracked.join("db"));
    let log_bytes = directory_bytes(&tracked.join("journal"));
    let writes = intent + main + confirm;
    assert!(writes <= journal_times.iter().sum());
    eprintln!("journal stages: intent={intent:?} main={main:?} confirm={confirm:?}");
    report("journal", journal_times, elapsed, main_bytes + log_bytes);
}

#[test]
fn explorer_pages_authenticated_transfers_in_block_order() {
    let mut chain = Chain::new().unwrap();
    for height in 1..=100 {
        chain.append_at(&candidate(&chain), height * 60).unwrap();
    }
    let view = chain.snapshot();
    let mut point = *view.coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    let mut transfers = Vec::new();
    let mut ids = Vec::new();
    for fee in 0..33 {
        let (next, bytes) = spend(view.network, point, BLOCK_SUBSIDY - fee);
        transfers.push(bytes);
        ids.push(next.txid);
        point = next;
    }
    let batch: Vec<_> = transfers.iter().map(Vec::as_slice).collect();
    let reward = payout(BLOCK_SUBSIDY + 33);
    let mut block = chain
        .mine_candidate(6060, &reward, &batch, 100_000)
        .unwrap();
    chain.append_at(&block, 6060).unwrap();
    let page = chain.inspect_block(101, &block, 0).unwrap();
    assert_eq!(page.transfers, 33);
    assert_eq!(page.ids, ids[..32]);
    let last = chain.inspect_block(101, &block, 32).unwrap();
    assert_eq!(last.ids, ids[32..]);
    assert!(chain.inspect_block(101, &block, 33).is_none());
    assert!(chain.inspect_block(100, &block, 0).is_none());
    *block.last_mut().unwrap() ^= 1;
    assert!(chain.inspect_block(101, &block, 0).is_none());
}

#[test]
fn reject_changed_block_header_and_coin_without_repair() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let mut store = Store::create(&path).unwrap();
    let block = candidate(store.chain());
    store.append_at(&block, 60).unwrap();
    let expected = store.chain().checkpoint();
    let point = *store.chain().snapshot().coins.keys().next().unwrap();
    drop(store);

    let mut coin = vec![b'u'];
    coin.extend(point.txid);
    coin.extend(point.index.to_be_bytes());
    let mut header = vec![b'h'];
    header.extend(expected.tip);
    let mut body = vec![b'b'];
    body.extend(expected.tip);
    for key in [body, header, coin] {
        let db = DB::open(&Options::default(), &path).unwrap();
        let original = db.get(&key).unwrap().unwrap();
        let mut changed = original.clone();
        *changed.last_mut().unwrap() ^= 1;
        db.put(&key, &changed).unwrap();
        drop(db);

        let result = Store::open(&path, expected, 60);
        if key[0] == b'b' {
            let root_error = lolcoin_core::devnet::v2::Error::Root;
            assert!(matches!(result, Err(Error::Block(e)) if e == root_error));
        } else {
            assert!(matches!(result, Err(Error::Inconsistent)));
        }
        let db = DB::open(&Options::default(), &path).unwrap();
        assert_eq!(db.get(&key).unwrap().unwrap(), changed);
        db.put(&key, original).unwrap();
        drop(db);
        Store::open(&path, expected, 60).unwrap();
    }
}

type Blocks = Vec<Vec<u8>>;

fn fork_histories() -> (Chain, Blocks, Chain, Blocks) {
    let mut slow = Chain::new().unwrap();
    let mut fast = Chain::new().unwrap();
    let mut left = Vec::new();
    for height in 1..=105 {
        let block = candidate(&slow);
        slow.append_at(&block, height * 60).unwrap();
        fast.append_at(&block, height * 60).unwrap();
        left.push(block);
    }
    let mut right = left.clone();
    let view = slow.snapshot();
    let source = *view.coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    let (_, tx) = spend(view.network, source, BLOCK_SUBSIDY);
    let reward = payout(BLOCK_SUBSIDY);
    let first = slow.mine_candidate(6360, &reward, &[&tx], 100_000).unwrap();
    slow.append_at(&first, 6360).unwrap();
    left.push(first);
    for height in 107..=126 {
        let block = candidate(&slow);
        slow.append_at(&block, height * 60).unwrap();
        left.push(block);
    }
    for time in 6301..=6320 {
        let block = fast.mine_candidate(time, &reward, &[], 100_000).unwrap();
        fast.append_at(&block, time).unwrap();
        right.push(block);
    }
    (slow, left, fast, right)
}

#[test]
fn refused_reorg_restores_the_spend_and_undo_window() {
    let (mut chain, _, fast, right) = fork_histories();
    let before = chain.checkpoint();
    let depth = chain.undo_depth();
    let view = fast.snapshot();
    let source = *view.coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    let mut calls = 0;
    for _ in 0..2 {
        let result = chain.try_recent(105, &right[105..], 7560, |new, fork, effects| {
            calls += 1;
            assert_eq!(fork.common_height, 105);
            assert_eq!(new.checkpoint(), fast.checkpoint());
            assert!(effects.points.contains(&source));
            assert!(new.snapshot().coins.contains_key(&source));
            Err(Error::ReopenRequired)
        });
        assert!(matches!(result, Err(Error::ReopenRequired)));
        assert_eq!(chain.checkpoint(), before);
        assert_eq!(chain.undo_depth(), depth);
        assert!(!chain.snapshot().coins.contains_key(&source));
    }
    assert_eq!(calls, 2);
}

fn same_coins(left: &Chain, right: &Chain) {
    let expected = right.snapshot().coins;
    assert_eq!(left.snapshot().coins.len(), expected.len());
    for (point, coin) in left.snapshot().coins {
        let other = &expected[point];
        assert_eq!(coin.height, other.height);
        assert_eq!(coin.coinbase, other.coinbase);
        assert_eq!(coin.output.amount, other.output.amount);
        let policy = coin.output.condition.encode();
        assert_eq!(policy, other.output.condition.encode());
    }
}

#[test]
fn deep_fork_rewinds_without_replay_and_survives_reopen() {
    const NOW: u64 = 250_000;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state");
    let mut store = JournaledStore::create(&path).unwrap();
    let mut reference = Chain::new().unwrap();
    let mut blocks = Vec::new();
    let reward = payout(BLOCK_SUBSIDY);
    for height in 1..=4097 {
        let time = height * 60;
        let block = reference
            .mine_candidate(time, &reward, &[], 100_000)
            .unwrap();
        reference.append_at(&block, NOW).unwrap();
        blocks.push(block);
    }
    assert_eq!(reference.undo_depth(), 4096);
    let missed = reference.try_recent::<Error>(0, &[], NOW, |_, _, _| {
        panic!("evicted state must not be used")
    });
    assert_eq!(missed.unwrap(), None);
    let outcome = store.consider(&blocks, NOW).unwrap();
    assert!(matches!(outcome, Outcome::Switched(_)));
    assert_eq!(store.chain().checkpoint(), reference.checkpoint());
    assert_eq!(store.consider(&blocks, NOW).unwrap(), Outcome::Equal);

    // Build an independent fork after a long shared prefix.
    let mut other = Chain::new().unwrap();
    for block in &blocks[..3840] {
        other.append_at(block, NOW).unwrap();
    }
    let mut suffix = Vec::new();
    for height in 3841..=4098 {
        let time = height * 60 - 1;
        let block = other.mine_candidate(time, &reward, &[], 100_000).unwrap();
        other.append_at(&block, NOW).unwrap();
        suffix.push(block);
    }
    let before = reference.checkpoint();
    let refused = reference.try_recent(3840, &suffix, NOW, |new, fork, effects| {
        assert_eq!(fork.common_height, 3840);
        assert_eq!(new.checkpoint(), other.checkpoint());
        assert!(effects.matches_detached(256, &blocks[3840]));
        Err(Error::ReopenRequired)
    });
    assert!(matches!(refused, Err(Error::ReopenRequired)));
    assert_eq!(reference.checkpoint(), before);
    assert_eq!(reference.undo_depth(), 4096);
    same_coins(&reference, store.chain());

    let result = store
        .consider_suffix(3840, &suffix, NOW, &mut Vec::new(), 0)
        .unwrap();
    assert!(matches!(result, Outcome::Switched(_)));
    let block = candidate(&other);
    other.append_at(&block, NOW).unwrap();
    store
        .consider_suffix(4098, &[block], NOW, &mut Vec::new(), 0)
        .unwrap();
    drop(store);
    let (store, status) = JournaledStore::open(&path, NOW).unwrap();
    assert_eq!(status, Recovery::Clean);
    assert_eq!(store.chain().checkpoint(), other.checkpoint());
    same_coins(store.chain(), &other);
    assert_eq!(store.chain().undo_depth(), 4096);
}

#[test]
fn shorter_fork_restores_spent_coin_and_removes_stale_records() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state");
    let (slow, left, fast, mut right) = fork_histories();
    let mut store = JournaledStore::create(&path).unwrap();
    for block in &left {
        store.append_at(block, 7560).unwrap();
    }
    let view = fast.snapshot();
    let source = view.coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    assert!(!store.chain().snapshot().coins.contains_key(source));
    right.push(vec![0]);
    assert!(matches!(store.consider(&right, 7560), Err(Error::Block(_))));
    right.pop();
    assert_eq!(store.chain().checkpoint(), slow.checkpoint());
    drop(store);
    let (mut store, status) = JournaledStore::open(&path, 7560).unwrap();
    assert_eq!(status, Recovery::Clean);
    let mut pending = Vec::new();
    assert_eq!(store.chain().undo_depth(), 126);
    // A suffix that skips its first block cannot extend the selected anchor.
    let bad = store.consider_suffix(105, &right[106..], 7560, &mut pending, 1_000_000);
    assert!(matches!(bad, Err(Error::Block(_))));
    assert_eq!(store.chain().checkpoint(), slow.checkpoint());
    assert!(pending.is_empty());
    // A sparse locator can select an anchor before the actual divergence.
    let change = store.consider_suffix(100, &right[100..], 7560, &mut pending, 1_000_000);
    let Outcome::Switched(fork) = change.unwrap() else {
        panic!("shorter heavier history must win");
    };
    assert_eq!(fork.common_height, 105);
    let (_, detached) = spend(view.network, *source, BLOCK_SUBSIDY);
    assert_eq!(pending, vec![detached]);
    assert_eq!(store.block(105).unwrap(), left[104]);
    assert_eq!(store.block(106).unwrap(), right[105]);
    assert!(store.block(126).is_err());
    assert_eq!(store.consider(&left, 7560).unwrap(), Outcome::Lighter);
    assert_eq!(store.consider(&right, 7560).unwrap(), Outcome::Equal);
    drop(store);
    let (store, status) = JournaledStore::open(&path, 7560).unwrap();
    assert_eq!(status, Recovery::Clean);
    assert_eq!(store.chain().checkpoint(), fast.checkpoint());
    assert!(store.chain().snapshot().coins.contains_key(source));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by the separately linked WAL fault job"]
fn wal_sync_boundary() {
    use std::path::Path;
    use std::process::Command;

    const CASE: &str = "LOLCOIN_WAL_CASE";
    if let Ok(mode) = std::env::var(CASE) {
        let mut store = JournaledStore::create(Path::new("state")).unwrap();
        let switch = std::env::var_os("LOLCOIN_SWITCH").is_some();
        let (left, right) = if switch {
            let (_, left, _, right) = fork_histories();
            (left, right)
        } else {
            (vec![candidate(store.chain())], Vec::new())
        };
        for block in left {
            store.append_at(&block, 7560).unwrap();
        }
        let before = store.chain().checkpoint();
        let second = candidate(store.chain());
        std::fs::write("armed", b"").unwrap();
        let result = if switch {
            store.consider(&right, 7560).map(|_| ())
        } else {
            store.append_at(&second, 120).map(|_| ())
        };
        let exit_code = match mode.as_str() {
            "io" => 83,
            "confirm-io" => 87,
            _ => panic!("WAL sync hook did not exit"),
        };
        assert!(matches!(result, Err(Error::Database(_))));
        assert_eq!(store.chain().checkpoint(), before);
        if switch {
            let retry = store.consider(&right, 7560);
            assert!(matches!(retry, Err(Error::ReopenRequired)));
        } else {
            assert_eq!(store.chain().snapshot().coins.len(), 1);
        }
        let retry = store.append_at(&second, 120);
        assert!(matches!(retry, Err(Error::ReopenRequired)));
        std::process::exit(exit_code);
    }

    let mut reference = Chain::new().unwrap();
    let first = candidate(&reference);
    reference.append_at(&first, 60).unwrap();
    let before = reference.checkpoint();
    let second = candidate(&reference);
    reference.append_at(&second, 120).unwrap();
    let after = reference.checkpoint();

    let cases = [
        ("stop", 81),
        ("after", 82),
        ("io", 83),
        ("intent", 84),
        ("confirm-stop", 85),
        ("confirm-after", 86),
        ("confirm-io", 87),
    ];
    let (slow, _, fast, _) = fork_histories();
    let histories = [
        (false, before, after),
        (true, slow.checkpoint(), fast.checkpoint()),
    ];
    for (switch, before, after) in histories {
        for (mode, code) in cases {
            let root = tempfile::tempdir().unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap());
            child.env_remove("LOLCOIN_SWITCH");
            if switch {
                child.env("LOLCOIN_SWITCH", "1");
            }
            let status = child
                .current_dir(root.path())
                .env(CASE, mode)
                .args(["--ignored", "--exact", "wal_sync_boundary"])
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(code), "mode={mode}");
            let path = root.path().join("state");
            let (recovered, outcome) = JournaledStore::open(&path, 7560).unwrap();
            let checkpoint = recovered.chain().checkpoint();
            match outcome {
                Recovery::NotApplied => assert_eq!(checkpoint, before),
                Recovery::Applied => assert_eq!(checkpoint, after),
                Recovery::Clean => assert!(mode.starts_with("confirm-")),
            }
            if mode.starts_with("confirm-") {
                // The main batch has already synced. Do not roll back even on EIO.
                assert_eq!(checkpoint, after);
                if mode == "confirm-after" {
                    assert_eq!(outcome, Recovery::Clean);
                }
            }
            if mode == "after" {
                assert_eq!(outcome, Recovery::Applied);
            }
            if mode == "intent" {
                assert_eq!(outcome, Recovery::NotApplied);
            }
            let height = checkpoint.height;
            assert_eq!(recovered.chain().snapshot().coins.len() as u64, height);
            drop(recovered);
            let (mut reopened, status) = JournaledStore::open(&path, 7560).unwrap();
            assert_eq!(status, Recovery::Clean);
            assert_eq!(reopened.chain().checkpoint(), checkpoint);
            let next = candidate(reopened.chain());
            reopened.append_at(&next, 7680).unwrap();
            let extended = reopened.chain().checkpoint();
            assert_eq!(extended.height, height + 1);
            drop(reopened);
            let (final_store, status) = JournaledStore::open(&path, 7680).unwrap();
            assert_eq!(status, Recovery::Clean);
            assert_eq!(final_store.chain().checkpoint(), extended);
            eprintln!("wal switch={switch} case={mode} outcome={outcome:?} height={height}");
        }
    }
}

#[test]
fn journal_reopens_and_rejects_missing_or_truncated_metadata() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state");
    let mut store = JournaledStore::create(&path).unwrap();
    let first = candidate(store.chain());
    store.append_at(&first, 60).unwrap();
    let expected = store.chain().checkpoint();
    assert!(store.append_at(&first, 60).is_err());
    drop(store);
    let (reopened, state) = JournaledStore::open(&path, 60).unwrap();
    assert_eq!(state, Recovery::Clean);
    assert_eq!(reopened.chain().checkpoint(), expected);
    drop(reopened);

    let log = path.join("journal");
    let key = b"lolcoin/devnet-v2-draft1/checkpoint-1";
    let db = DB::open(&Options::default(), &log).unwrap();
    let valid = db.get(key).unwrap().unwrap();
    let mut truncated = valid.clone();
    truncated[0] = 1;
    db.put(key, &truncated).unwrap();
    drop(db);
    assert!(JournaledStore::open(&path, 60).is_err());
    let db = DB::open(&Options::default(), &log).unwrap();
    db.delete(key).unwrap();
    drop(db);
    assert!(JournaledStore::open(&path, 60).is_err());
}

#[test]
fn journal_never_repairs_an_unexpected_tip_or_wrong_parent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state");
    let mut store = JournaledStore::create(&path).unwrap();
    let first = candidate(store.chain());
    store.append_at(&first, 60).unwrap();
    let before = store.chain().checkpoint();
    let second = candidate(store.chain());
    store.append_at(&second, 120).unwrap();
    let after = store.chain().checkpoint();
    drop(store);

    let log = path.join("journal");
    let key = b"lolcoin/devnet-v2-draft1/checkpoint-1";
    let mut pending = vec![1];
    pending.extend(before.network);
    pending.extend(before.height.to_be_bytes());
    pending.extend(before.tip);
    pending.extend(after.tip);
    for offset in [1, 41, 73] {
        let mut wrong = pending.clone();
        wrong[offset] ^= 1;
        let db = DB::open(&Options::default(), &log).unwrap();
        db.put(key, &wrong).unwrap();
        drop(db);
        let result = JournaledStore::open(&path, 120);
        assert!(matches!(result, Err(Error::Inconsistent)));
        let db = DB::open(&Options::default(), &log).unwrap();
        assert_eq!(db.get(key).unwrap().unwrap(), wrong);
    }
    let db = DB::open(&Options::default(), &log).unwrap();
    db.put(key, &pending).unwrap();
    drop(db);
    let (store, state) = JournaledStore::open(&path, 120).unwrap();
    assert_eq!(state, Recovery::Applied);
    assert_eq!(store.chain().checkpoint(), after);
}

#[test]
fn direct_open_cannot_bypass_a_journal() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tracked");
    let mut store = JournaledStore::create(&path).unwrap();
    let first = candidate(store.chain());
    store.append_at(&first, 60).unwrap();
    let checkpoint = store.chain().checkpoint();
    drop(store);

    let db = path.join("db");
    let result = Store::open(&db, checkpoint, 60);
    assert!(matches!(result, Err(Error::Inconsistent)));
    let (reopened, status) = JournaledStore::open(&path, 60).unwrap();
    assert_eq!(status, Recovery::Clean);
    assert_eq!(reopened.chain().checkpoint(), checkpoint);
    drop(reopened);

    // The original prototype used the same tag in both modes.
    let raw = DB::open(&Options::default(), &db).unwrap();
    raw.put(b"schema", b"lolcoin/devnet-v2-draft1/storage-1")
        .unwrap();
    drop(raw);
    let mut legacy = Store::open(&db, checkpoint, 60).unwrap();
    let second = candidate(legacy.chain());
    let rejected = legacy.append_at(&second, 120);
    assert!(matches!(rejected, Err(Error::LegacyReadOnly)));
    assert_eq!(legacy.chain().checkpoint(), checkpoint);
    drop(legacy);
    let (mut verified, status) = JournaledStore::open(&path, 60).unwrap();
    assert_eq!(status, Recovery::Clean);
    verified.append_at(&second, 120).unwrap();
    assert_eq!(verified.chain().checkpoint().height, 2);
}

#[test]
fn matching_genesis_does_not_make_a_plain_database_journaled() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tracked");
    let tracked = JournaledStore::create(&path).unwrap();
    let genesis = tracked.chain().checkpoint();
    drop(tracked);
    let backup = path.join("original");
    let db = path.join("db");
    std::fs::rename(&db, &backup).unwrap();
    let plain = Store::create(&db).unwrap();
    assert_eq!(plain.chain().checkpoint(), genesis);
    drop(plain);
    let result = JournaledStore::open(&path, 0);
    assert!(matches!(result, Err(Error::Inconsistent)));
    let plain = Store::open(&db, genesis, 0).unwrap();
    assert_eq!(plain.chain().checkpoint(), genesis);
}
