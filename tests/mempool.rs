use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::Chain;
use lolcoin_core::mempool::{Error, Mempool};
use lolcoin_core::transfer::{Output, Transfer, TransferError};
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
