use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::v2::Chain;
use lolcoin_core::policy::{Locks, Policy, Proof};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Input as Source, Output as Pay, Signing};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::wire_v2::{Input, Output, Transaction};
use lolcoin_core::BLOCK_SUBSIDY;
use lolcoin_storage::{Error, Store};
use rocksdb::{Options, DB};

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

#[test]
fn reopen_ten_thousand_dependent_spends() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let mut store = Store::create(&path).unwrap();
    let mut reference = Chain::new().unwrap();
    let net = reference.snapshot().network;
    for height in 1..=109 {
        let block = candidate(&reference);
        reference.append_at(&block, height * 60).unwrap();
        store.append_at(&block, height * 60).unwrap();
    }
    let coins = reference.snapshot().coins;
    let mut point = *coins.iter().find(|(_, c)| c.height == 1).unwrap().0;
    let reward = payout(BLOCK_SUBSIDY + 10);
    let mut amount = BLOCK_SUBSIDY;
    for height in 110..=1109 {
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
        assert_eq!(store.append_at(&block, time).unwrap(), 10);
    }
    let expected = reference.checkpoint();
    assert_eq!(store.chain().checkpoint(), expected);
    drop(store);
    let start = std::time::Instant::now();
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
    let bytes: u64 = std::fs::read_dir(&path)
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    eprintln!("rocksdb height=1109 tx=10000 reopen={elapsed:?} bytes={bytes}");
}
