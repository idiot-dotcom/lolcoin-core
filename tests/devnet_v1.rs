use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::consensus::ConsensusError;
use lolcoin_core::devnet::{Chain, Error};
use lolcoin_core::transfer::{Output, Transfer, TransferError};
use lolcoin_core::wire::{Error as BodyError, Transaction, BLOCK_LIMIT, HEADER_SIZE};
use lolcoin_core::BLOCK_SUBSIDY;

fn key() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}

fn output(amount: u64) -> Output {
    Output {
        amount,
        owner: key().verifying_key().to_bytes(),
    }
}

fn reward(height: u64) -> Transaction {
    Transaction::Coinbase(height, vec![output(BLOCK_SUBSIDY)])
}

fn mine(chain: &Chain, txs: &[Transaction]) -> Vec<u8> {
    let time = (chain.height() + 1) * 60;
    chain.mine_candidate(time, txs, 100_000).unwrap()
}

#[test]
fn first_reward_matures_at_height_101() {
    let mut chain = Chain::new().unwrap();
    let mut peer = Chain::new().unwrap();
    assert!(chain.utxos().is_empty());
    assert_eq!(chain.network_id(), peer.network_id());
    for height in 1..=99 {
        let block = mine(&chain, &[reward(height)]);
        assert_eq!(block.len(), HEADER_SIZE + 4 + 58);
        assert_eq!(chain.append_at(&block, height * 60), Ok(0));
        assert_eq!(peer.append_at(&block, height * 60), Ok(0));
    }
    let (&point, &coin) = chain.utxos().iter().find(|(_, c)| c.height == 1).unwrap();
    let spend = || {
        let tx = Transfer {
            version: 1,
            inputs: vec![point],
            outputs: vec![output(BLOCK_SUBSIDY - 10)],
        };
        let msg = tx.signature_message(peer.network_id(), 0, &coin).unwrap();
        Transaction::Regular(tx, vec![key().sign(&msg).to_bytes()])
    };
    let early = mine(&chain, &[reward(100), spend()]);
    let immature = BodyError::Transfer(TransferError::Immature);
    assert_eq!(chain.append_at(&early, 6000), Err(Error::Body(immature)));
    assert_eq!(chain.tip(), peer.tip());
    assert_eq!(chain.utxos(), peer.utxos());

    let block = mine(&chain, &[reward(100)]);
    assert_eq!(chain.append_at(&block, 6000), Ok(0));
    let cb = Transaction::Coinbase(101, vec![output(BLOCK_SUBSIDY + 10)]);
    let last = mine(&chain, &[cb, spend()]);
    assert_eq!(chain.append_at(&last, 6060), Ok(10));
    assert_eq!(peer.append_at(&block, 6000), Ok(0));
    assert_eq!(peer.append_at(&last, 6060), Ok(10));
    assert_eq!(chain.tip(), peer.tip());
    assert_eq!(chain.utxos(), peer.utxos());
    assert!(!chain.utxos().contains_key(&point));
    let total: u64 = chain.utxos().values().map(|c| c.output.amount).sum();
    assert_eq!(total, 101 * BLOCK_SUBSIDY);
}

#[test]
fn invalid_block_preserves_both_header_and_coins() {
    let mut chain = Chain::new().unwrap();
    let genesis = chain.tip().clone();
    let mut block = mine(&chain, &[reward(1)]);
    block[HEADER_SIZE + 25] ^= 1;
    let mismatch = Error::Body(BodyError::Root);
    assert_eq!(chain.append_at(&block, 60), Err(mismatch));
    block[4] ^= 1;
    let parent = Error::Consensus(ConsensusError::WrongParent);
    assert_eq!(chain.append_at(&block, 60), Err(parent));
    let huge = vec![0; BLOCK_LIMIT + 1];
    assert_eq!(chain.append_at(&huge, 60), Err(Error::Size));
    assert_eq!(chain.append_at(&[0; 52], 60), Err(Error::Size));
    assert_eq!(chain.tip(), &genesis);
    assert!(chain.utxos().is_empty());
}

#[test]
fn devnet_clock_and_replay() {
    let mut chain = Chain::new().unwrap();
    let old = chain.mine_candidate(0, &[reward(1)], 100_000).unwrap();
    let past = Error::Consensus(ConsensusError::TimestampTooOld);
    assert_eq!(chain.append_at(&old, 0), Err(past));
    let future = chain.mine_candidate(7201, &[reward(1)], 100_000).unwrap();
    let late = Error::Consensus(ConsensusError::TimestampTooFarInFuture);
    assert_eq!(chain.append_at(&future, 0), Err(late));
    assert_eq!(chain.append_at(&future, 1), Ok(0));
    assert!(chain.append_at(&future, 1).is_err());
    assert_eq!(chain.height(), 1);
    assert_eq!(chain.utxos().len(), 1);
}
