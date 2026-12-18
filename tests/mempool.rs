use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::Chain;
use lolcoin_core::mempool::{Error, Mempool};
use lolcoin_core::transfer::{Coin, OutPoint, Output, Transfer, TransferError};
use lolcoin_core::wire::Transaction;

fn key() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

fn output(amount: u64) -> Output {
    Output {
        owner: key().verifying_key().to_bytes(),
        amount,
    }
}

fn append(chain: &mut Chain, spend: Option<&[u8]>) {
    let height = chain.height() + 1;
    let mut txs = vec![Transaction::Coinbase(height, vec![output(500); 3])];
    if let Some(bytes) = spend {
        txs.push(Transaction::decode(bytes).unwrap());
    }
    let time = height * 60;
    let block = chain.mine_candidate(time, &txs, 100_000).unwrap();
    chain.append_at(&block, time).unwrap();
}

fn fixture() -> Chain {
    let mut chain = Chain::new().unwrap();
    for _ in 0..100 {
        append(&mut chain, None);
    }
    chain
}

fn spend(chain: &Chain, index: u32, amounts: &[u64]) -> Vec<u8> {
    let (&point, coin) = chain
        .utxos()
        .iter()
        .find(|(p, c)| c.height == 1 && p.index == index)
        .unwrap();
    let tx = Transfer {
        version: 1,
        inputs: vec![point],
        outputs: amounts.iter().copied().map(output).collect(),
    };
    let msg = tx.signature_message(chain.network_id(), 0, coin).unwrap();
    let signature = key().sign(&msg).to_bytes();
    Transaction::Regular(tx, vec![signature]).encode().unwrap()
}

#[test]
fn invalid_entries_never_reserve_inputs() {
    let chain = fixture();
    let before = chain.utxos().clone();
    let tx = spend(&chain, 0, &[490]);
    let mut pool = Mempool::new(&chain, 500);
    let cb = Transaction::Coinbase(101, vec![output(1)])
        .encode()
        .unwrap();
    assert_eq!(pool.admit(&chain, &cb), Err(Error::Coinbase));
    let mut bad = tx.clone();
    bad[90] ^= 1;
    let error = Error::Invalid(TransferError::InvalidSignature);
    assert_eq!(pool.admit(&chain, &bad), Err(error));
    assert_eq!(pool.used_bytes(), 0);
    pool.admit(&chain, &tx).unwrap();
    assert_eq!(pool.admit(&chain, &tx), Err(Error::Duplicate));
    let conflict = spend(&chain, 0, &[480]);
    assert_eq!(pool.admit(&chain, &conflict), Err(Error::Conflict));
    assert_eq!(pool.used_bytes(), tx.len());
    assert_eq!(chain.utxos(), &before);
}

#[test]
fn fee_rate_and_byte_budgets() {
    let chain = fixture();
    // 10 / 154 больше 11 / 195, хотя абсолютная комиссия меньше.
    let small = spend(&chain, 0, &[490]);
    let large = spend(&chain, 1, &[400, 89]);
    let extra = spend(&chain, 2, &[499]);
    let limit = small.len() + large.len();
    let mut pool = Mempool::new(&chain, limit);
    pool.admit(&chain, &large).unwrap();
    pool.admit(&chain, &small).unwrap();
    assert_eq!(pool.used_bytes(), limit);
    assert_eq!(pool.admit(&chain, &extra), Err(Error::Full));
    let selected = pool.select(&chain, limit).unwrap();
    assert_eq!(selected, vec![small.as_slice(), large.as_slice()]);
    assert_eq!(pool.select(&chain, 195).unwrap(), vec![small.as_slice()]);
    assert!(pool.select(&chain, 153).unwrap().is_empty());
}

#[test]
fn refresh_releases_spent_inputs_and_preserves_valid_entries() {
    let mut chain = fixture();
    let first = spend(&chain, 0, &[490]);
    let second = spend(&chain, 1, &[485]);
    let other = spend(&chain, 0, &[400]);
    let mut pool = Mempool::new(&chain, 1000);
    let id = pool.admit(&chain, &first).unwrap();
    pool.admit(&chain, &second).unwrap();
    append(&mut chain, Some(&other));
    assert_eq!(pool.select(&chain, 500), Err(Error::StaleTip));
    assert_eq!(pool.admit(&chain, &second), Err(Error::StaleTip));
    let missing = Error::Invalid(TransferError::Missing);
    assert_eq!(pool.refresh(&chain), vec![(id, missing)]);
    assert_eq!(pool.used_bytes(), second.len());
    let selected = pool.select(&chain, 500).unwrap();
    assert_eq!(selected, vec![second.as_slice()]);
    append(&mut chain, Some(selected[0]));
    assert_eq!(pool.refresh(&chain).len(), 1);
    assert_eq!(pool.used_bytes(), 0);
}

fn child(chain: &Chain, parents: &[&[u8]], amount: u64) -> Vec<u8> {
    let net = chain.network_id();
    let mut inputs = Vec::new();
    let mut coins = Vec::new();
    for bytes in parents {
        let Transaction::Regular(tx, _) = Transaction::decode(bytes).unwrap() else {
            unreachable!()
        };
        let txid = tx.txid(net).unwrap();
        inputs.push(OutPoint { txid, index: 0 });
        coins.push(Coin {
            output: tx.outputs[0],
            height: chain.height() + 1,
            coinbase: false,
        });
    }
    let tx = Transfer {
        version: 1,
        inputs,
        outputs: vec![output(amount)],
    };
    let mut signatures = Vec::new();
    for (i, coin) in coins.iter().enumerate() {
        let msg = tx.signature_message(net, i as u32, coin).unwrap();
        signatures.push(key().sign(&msg).to_bytes());
    }
    Transaction::Regular(tx, signatures).encode().unwrap()
}

#[test]
fn dependent_spend_survives_parent_confirmation() {
    let mut chain = fixture();
    let parent = spend(&chain, 0, &[499]);
    let next = child(&chain, &[&parent], 400);
    let mut pool = Mempool::new(&chain, 1000);
    let missing = Error::Invalid(TransferError::Missing);
    assert_eq!(pool.admit(&chain, &next), Err(missing));
    let id = pool.admit(&chain, &parent).unwrap();
    pool.admit(&chain, &next).unwrap();
    let other = child(&chain, &[&parent], 399);
    assert_eq!(pool.admit(&chain, &other), Err(Error::Conflict));
    let single = pool.select(&chain, parent.len()).unwrap();
    assert_eq!(single, vec![parent.as_slice()]);
    append(&mut chain, Some(&parent));
    let removed = pool.refresh(&chain);
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].0, id);
    assert_eq!(pool.select(&chain, 500).unwrap(), vec![next.as_slice()]);
    append(&mut chain, Some(&next));
    pool.refresh(&chain);
    assert_eq!(pool.used_bytes(), 0);
}

#[test]
fn multiple_parents_precede_high_fee_child_in_a_valid_block() {
    let mut chain = fixture();
    let a = spend(&chain, 0, &[499]);
    let b = spend(&chain, 1, &[498]);
    let c = child(&chain, &[&a, &b], 900);
    let mut pool = Mempool::new(&chain, 1000);
    for bytes in [&a, &b, &c] {
        pool.admit(&chain, bytes).unwrap();
    }
    assert!(pool.refresh(&chain).is_empty());
    let order = vec![b.as_slice(), a.as_slice(), c.as_slice()];
    let limit = pool.used_bytes();
    assert_eq!(pool.select(&chain, limit - 1).unwrap(), order[..2]);
    let selected = pool.select(&chain, limit).unwrap();
    assert_eq!(selected, order);
    let mut txs = vec![Transaction::Coinbase(101, vec![output(500)])];
    for bytes in selected {
        txs.push(Transaction::decode(bytes).unwrap());
    }
    let block = chain.mine_candidate(6060, &txs, 100_000).unwrap();
    assert_eq!(chain.append_at(&block, 6060), Ok(100));
    assert_eq!(pool.refresh(&chain).len(), 3);
    assert_eq!(pool.used_bytes(), 0);
}

#[test]
fn conflicting_block_removes_descendants_and_keeps_other_spends() {
    let mut chain = fixture();
    let a = spend(&chain, 0, &[490]);
    let b = child(&chain, &[&a], 480);
    let c = child(&chain, &[&b], 470);
    let other = spend(&chain, 1, &[460]);
    let conflict = spend(&chain, 0, &[450]);
    let mut pool = Mempool::new(&chain, 1000);
    for bytes in [&a, &b, &c, &other] {
        pool.admit(&chain, bytes).unwrap();
    }
    append(&mut chain, Some(&conflict));
    assert_eq!(pool.refresh(&chain).len(), 3);
    assert_eq!(pool.used_bytes(), other.len());
    assert_eq!(pool.select(&chain, 1000).unwrap(), vec![other.as_slice()]);
}

#[test]
fn trimming_releases_only_evicted_inputs() {
    let mut chain = fixture();
    let parent = spend(&chain, 0, &[499]);
    let next = child(&chain, &[&parent], 300);
    let independent = spend(&chain, 1, &[490]);
    let replacement = spend(&chain, 0, &[450]);
    let mut pool = Mempool::new(&chain, 1000);
    let a = pool.admit(&chain, &parent).unwrap();
    let b = pool.admit(&chain, &next).unwrap();
    pool.admit(&chain, &independent).unwrap();
    let before = pool.used_bytes();
    assert!(pool.trim_to(&chain, before).unwrap().is_empty());
    let removed = pool.trim_to(&chain, independent.len()).unwrap();
    assert_eq!(removed, vec![a, b]);
    assert_eq!(pool.used_bytes(), independent.len());
    pool.admit(&chain, &replacement).unwrap();
    let other = spend(&chain, 1, &[430]);
    assert_eq!(pool.admit(&chain, &other), Err(Error::Conflict));
    append(&mut chain, None);
    assert_eq!(pool.trim_to(&chain, 0), Err(Error::StaleTip));
    assert_eq!(pool.used_bytes(), independent.len() + replacement.len());
    assert!(pool.refresh(&chain).is_empty());
    assert_eq!(pool.trim_to(&chain, 0).unwrap().len(), 2);
    assert_eq!(pool.used_bytes(), 0);
    pool.admit(&chain, &parent).unwrap();
    pool.admit(&chain, &next).unwrap();
    assert_eq!(pool.trim_to(&chain, parent.len()).unwrap(), vec![b]);
    assert_eq!(pool.used_bytes(), parent.len());
}

#[test]
fn eviction_requires_strictly_higher_rate_and_valid_signature() {
    let chain = fixture();
    let original = spend(&chain, 0, &[490]);
    let equal = spend(&chain, 1, &[490]);
    let better = spend(&chain, 1, &[489]);
    let mut bad = better.clone();
    bad[90] ^= 1;
    let mut pool = Mempool::new(&chain, original.len());
    pool.admit(&chain, &original).unwrap();
    assert_eq!(pool.admit(&chain, &equal), Err(Error::Full));
    let error = Error::Invalid(TransferError::InvalidSignature);
    assert_eq!(pool.admit(&chain, &bad), Err(error));
    let conflict = spend(&chain, 0, &[1]);
    assert_eq!(pool.admit(&chain, &conflict), Err(Error::Conflict));
    let selected = pool.select(&chain, 1000).unwrap();
    assert_eq!(selected, vec![original.as_slice()]);
    pool.admit(&chain, &better).unwrap();
    assert_eq!(pool.used_bytes(), better.len());
    assert_eq!(pool.select(&chain, 1000).unwrap(), vec![better.as_slice()]);
    pool.admit(&chain, &conflict).unwrap();
}

#[test]
fn partial_eviction_plan_is_discarded_when_space_is_insufficient() {
    let chain = fixture();
    let low = spend(&chain, 0, &[499]);
    let high = spend(&chain, 1, &[490]);
    // Ставка 11/195 меньше 10/154. Удаление только дешёвого входа не поможет.
    let large = spend(&chain, 2, &[400, 89]);
    let limit = low.len() + high.len();
    let mut pool = Mempool::new(&chain, limit);
    pool.admit(&chain, &low).unwrap();
    pool.admit(&chain, &high).unwrap();
    assert_eq!(pool.admit(&chain, &large), Err(Error::Full));
    assert_eq!(pool.used_bytes(), limit);
    let selected = pool.select(&chain, limit).unwrap();
    assert_eq!(selected, vec![high.as_slice(), low.as_slice()]);
    let better = spend(&chain, 2, &[400, 50]);
    pool.admit(&chain, &better).unwrap();
    assert_eq!(pool.used_bytes(), better.len());
    assert!(pool.refresh(&chain).is_empty());
}

#[test]
fn eviction_protects_all_ancestors_and_removes_leaves_first() {
    let chain = fixture();
    let a = spend(&chain, 0, &[499]);
    let b = child(&chain, &[&a], 497);
    let c = child(&chain, &[&b], 300);
    let other = spend(&chain, 1, &[495]);
    let mut pool = Mempool::new(&chain, a.len() * 3);
    for bytes in [&a, &b, &other] {
        pool.admit(&chain, bytes).unwrap();
    }
    pool.admit(&chain, &c).unwrap();
    let order = vec![a.as_slice(), b.as_slice(), c.as_slice()];
    assert_eq!(pool.select(&chain, 1000).unwrap(), order);
    let d = child(&chain, &[&c], 1);
    assert_eq!(pool.admit(&chain, &d), Err(Error::Full));
    assert_eq!(pool.admit(&chain, &other), Err(Error::Full));
    assert_eq!(pool.select(&chain, 1000).unwrap(), order);
    let replacement = spend(&chain, 2, &[1]);
    pool.admit(&chain, &replacement).unwrap();
    assert!(pool.refresh(&chain).is_empty());
    let remaining = vec![replacement.as_slice(), a.as_slice(), b.as_slice()];
    assert_eq!(pool.select(&chain, 1000).unwrap(), remaining);
}

#[test]
fn equal_rate_victim_is_independent_of_arrival_order() {
    let chain = fixture();
    let a = spend(&chain, 0, &[499]);
    let b = spend(&chain, 1, &[499]);
    let c = spend(&chain, 2, &[490]);
    for (first, second) in [(&a, &b), (&b, &a)] {
        let mut pool = Mempool::new(&chain, a.len() + b.len());
        let x = pool.admit(&chain, first).unwrap();
        let y = pool.admit(&chain, second).unwrap();
        let kept = if x < y { first } else { second };
        pool.admit(&chain, &c).unwrap();
        let selected = pool.select(&chain, 1000).unwrap();
        assert_eq!(selected, vec![c.as_slice(), kept.as_slice()]);
    }
}
