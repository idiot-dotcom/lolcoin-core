use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::devnet::{Chain, Error};
use lolcoin_core::transfer::{Coin, OutPoint, Output, Transfer};
use lolcoin_core::wire::{Error as BodyError, Transaction};
use lolcoin_core::BLOCK_SUBSIDY;
use std::time::Instant;

const SUBSIDY: u64 = 5_000_000_000;

fn output(amount: u64) -> Output {
    let key = SigningKey::from_bytes(&[1; 32]);
    Output {
        amount,
        owner: key.verifying_key().to_bytes(),
    }
}

fn supply(chain: &Chain) -> u128 {
    chain
        .utxos()
        .values()
        .map(|coin| u128::from(coin.output.amount))
        .sum()
}

fn mine(chain: &Chain, txs: &[Transaction]) -> Vec<u8> {
    let time = (chain.height() + 1) * 60;
    chain.mine_candidate(time, txs, 100_000).unwrap()
}

fn warmup() -> Chain {
    assert_eq!(BLOCK_SUBSIDY, SUBSIDY);
    let mut chain = Chain::new().unwrap();
    assert_eq!(supply(&chain), 0);
    for height in 1..=100 {
        let cb = Transaction::Coinbase(height, vec![output(SUBSIDY)]);
        let block = mine(&chain, &[cb]);
        assert_eq!(chain.append_at(&block, height * 60), Ok(0));
        assert_eq!(supply(&chain), u128::from(height * SUBSIDY));
    }
    chain
}

// Первый перевод тратит созревшую награду. Каждый следующий тратит предыдущий
// выход в том же блоке и платит одну минимальную единицу комиссии.
fn batch(chain: &Chain, count: u64, rewards: Vec<Output>) -> Vec<Transaction> {
    let height = chain.height() + 1;
    let mut txs = vec![Transaction::Coinbase(height, rewards)];
    let (&origin, &source) = chain
        .utxos()
        .iter()
        .find(|(_, coin)| coin.coinbase && coin.height == height - 100)
        .unwrap();
    let mut point = origin;
    let mut coin = source;
    let key = SigningKey::from_bytes(&[1; 32]);
    let net = chain.network_id();
    for _ in 0..count {
        let next = output(coin.output.amount - 1);
        let tx = Transfer {
            version: 1,
            inputs: vec![point],
            outputs: vec![next],
        };
        let message = tx.signature_message(net, 0, &coin).unwrap();
        let signature = key.sign(&message).to_bytes();
        point = OutPoint {
            txid: tx.txid(net).unwrap(),
            index: 0,
        };
        coin = Coin {
            output: next,
            height,
            coinbase: false,
        };
        txs.push(Transaction::Regular(tx, vec![signature]));
    }
    txs
}

#[test]
fn multiple_reward_outputs_cannot_hide_excess_issuance() {
    let mut chain = Chain::new().unwrap();
    let genesis = chain.tip().clone();
    for amounts in [[SUBSIDY, 1], [u64::MAX, 1], [0, SUBSIDY]] {
        let cb = Transaction::Coinbase(1, amounts.map(output).to_vec());
        let block = mine(&chain, &[cb]);
        let result = chain.append_at(&block, 60);
        assert_eq!(result, Err(Error::Body(BodyError::Reward)));
        assert_eq!(chain.tip(), &genesis);
        assert!(chain.utxos().is_empty());
    }
    let cb = Transaction::Coinbase(1, vec![output(1), output(SUBSIDY - 1)]);
    let block = mine(&chain, &[cb]);
    assert_eq!(chain.append_at(&block, 60), Ok(0));
    assert_eq!(supply(&chain), u128::from(SUBSIDY));
}

#[test]
fn fee_limit_rejects_one_extra_unit_and_allows_underclaim() {
    let mut chain = warmup();
    let before = chain.utxos().clone();
    let tip = chain.tip().clone();
    let invalid = batch(&chain, 3, vec![output(SUBSIDY), output(4)]);
    let block = mine(&chain, &invalid);
    let result = chain.append_at(&block, 6060);
    assert_eq!(result, Err(Error::Body(BodyError::Reward)));
    assert_eq!(chain.tip(), &tip);
    assert_eq!(chain.utxos(), &before);

    // Две единицы комиссии получены майнером, третья не зачисляется.
    let valid = batch(&chain, 3, vec![output(SUBSIDY), output(2)]);
    let block = mine(&chain, &valid);
    assert_eq!(chain.append_at(&block, 6060), Ok(3));
    assert_eq!(supply(&chain), u128::from(101 * SUBSIDY - 1));
}

#[test]
#[ignore = "Devnet v1 release load"]
fn signed_blocks_conserve_value() {
    let mut chain = warmup();
    let started = Instant::now();
    for height in 101..=1100 {
        let txs = batch(&chain, 10, vec![output(SUBSIDY + 10)]);
        let block = mine(&chain, &txs);
        assert_eq!(chain.append_at(&block, height * 60), Ok(10));
        assert_eq!(chain.height(), height);
        assert_eq!(chain.utxos().len(), height as usize);
        assert_eq!(supply(&chain), u128::from(height * SUBSIDY));
    }
    let elapsed = started.elapsed();
    let units = supply(&chain);
    eprintln!("height=1100 signed=10000 units={units} elapsed={elapsed:?}");
}

#[test]
#[ignore = "Devnet v1 full block"]
fn exact_million_byte_block() {
    let mut chain = warmup();
    // 84 + 4 + 17 + 97 * 41 + 6467 * 154 = 1 000 000.
    let mut rewards = vec![output(1); 97];
    rewards[0].amount = SUBSIDY + 6467 - 96;
    let txs = batch(&chain, 6467, rewards);
    let mut block = mine(&chain, &txs);
    assert_eq!(block.len(), 1_000_000);
    let before = chain.utxos().clone();
    let tip = chain.tip().clone();
    block.push(0);
    assert_eq!(chain.append_at(&block, 6060), Err(Error::Size));
    assert_eq!(chain.utxos(), &before);
    assert_eq!(chain.tip(), &tip);
    block.pop();
    let started = Instant::now();
    assert_eq!(chain.append_at(&block, 6060), Ok(6467));
    let elapsed = started.elapsed();
    assert_eq!(supply(&chain), u128::from(101 * SUBSIDY));
    assert_eq!(chain.utxos().len(), 197);
    eprintln!("bytes=1000000 signed=6467 validation={elapsed:?}");
}
