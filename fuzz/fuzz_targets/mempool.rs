#![no_main]

use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use lolcoin_core::devnet::Chain;
use lolcoin_core::mempool::Mempool;
use lolcoin_core::transfer::{Coin, OutPoint, Output, Transfer};
use lolcoin_core::wire::Transaction;
use std::sync::OnceLock;

struct Fixture {
    chain: Chain,
    txs: Vec<Vec<u8>>,
    rivals: Vec<Vec<u8>>,
}

fn setup() -> Fixture {
    let mut chain = Chain::new().unwrap();
    let key = SigningKey::from_bytes(&[5; 32]);
    let owner = key.verifying_key().to_bytes();
    for height in 1..=100 {
        let tx = Transaction::Coinbase(height, vec![Output { owner, amount: 500 }; 2]);
        let time = height * 60;
        let block = chain.mine_candidate(time, &[tx], 100_000).unwrap();
        chain.append_at(&block, time).unwrap();
    }
    let net = chain.network_id();
    let (&origin, &source) = chain.utxos().iter().find(|(_, c)| c.height == 1).unwrap();
    let mut point = origin;
    let mut coin = source;
    let mut txs = Vec::new();
    for amount in [499, 480, 440, 400] {
        let output = Output { owner, amount };
        let tx = Transfer {
            version: 1,
            inputs: vec![point],
            outputs: vec![output],
        };
        let message = tx.signature_message(net, 0, &coin).unwrap();
        let sig = key.sign(&message).to_bytes();
        point = OutPoint {
            txid: tx.txid(net).unwrap(),
            index: 0,
        };
        coin = Coin { output, height: 101, coinbase: false };
        txs.push(Transaction::Regular(tx, vec![sig]).encode().unwrap());
    }
    let other = OutPoint { index: 1 - origin.index, ..origin };
    let mut rivals = Vec::new();
    for fee in [1, 2, 19, 20, 40, 41] {
        let tx = Transfer {
            version: 1,
            inputs: vec![other],
            outputs: vec![Output { owner, amount: 500 - fee }],
        };
        let message = tx.signature_message(net, 0, &chain.utxos()[&other]).unwrap();
        let sig = key.sign(&message).to_bytes();
        rivals.push(Transaction::Regular(tx, vec![sig]).encode().unwrap());
    }
    Fixture { chain, txs, rivals }
}

static FIXTURE: OnceLock<Fixture> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let Some((&capacity, ops)) = data.split_first() else { return };
    let Fixture { chain, txs, rivals } = FIXTURE.get_or_init(setup);
    let size = txs[0].len();
    let limit = usize::from(capacity % 5) * size + usize::from(capacity / 5);
    let mut pool = Mempool::new(chain, limit);
    // Линейная цепочка позволяет независимо предсказать допустимый префикс.
    let mut accepted = 0;
    for &op in ops.iter().take(16) {
        let index = usize::from(op % 4);
        match (op / 4) % 4 {
            0 => {
                let valid = index == accepted && (accepted + 1) * size <= limit;
                assert_eq!(pool.admit(chain, &txs[index]).is_ok(), valid);
                accepted += usize::from(valid);
            }
            1 => {
                let mut damaged = txs[index].clone();
                *damaged.last_mut().unwrap() ^= 1;
                assert!(pool.admit(chain, &damaged).is_err());
            }
            2 => assert!(pool.refresh(chain).is_empty()),
            _ => {
                let target = usize::from(op / 16) * 64;
                let retained = accepted.min(target / size);
                let removed = pool.trim_to(chain, target).unwrap();
                assert_eq!(removed.len(), accepted - retained);
                accepted = retained;
            }
        }
        assert_eq!(pool.used_bytes(), accepted * size);
        let budget = usize::from(op) * 3;
        let selected = pool.select(chain, budget).unwrap();
        assert_eq!(selected.len(), accepted.min(budget / size));
        for (i, bytes) in selected.iter().enumerate() {
            assert_eq!(*bytes, txs[i].as_slice());
        }
    }
    // Независимый перевод может вытеснить только последний элемент цепочки.
    let choice = usize::from(capacity / 5) % rivals.len();
    let incoming = [1, 2, 19, 20, 40, 41][choice];
    let fits = (accepted + 1) * size <= limit;
    let wins = accepted > 0 && incoming > [1, 19, 40, 40][accepted - 1];
    let rival = rivals[choice].as_slice();
    assert_eq!(pool.admit(chain, rival).is_ok(), fits || wins);
    let selected = pool.select(chain, limit).unwrap();
    assert_eq!(selected.len(), accepted + usize::from(fits));
    assert_eq!(selected.contains(&rival), fits || wins);
    assert_eq!(pool.used_bytes(), selected.len() * size);
    let retained = accepted - usize::from(!fits && wins);
    let prefix: Vec<_> = selected.into_iter().filter(|b| *b != rival).collect();
    assert_eq!(prefix.len(), retained);
    for (i, bytes) in prefix.iter().enumerate() {
        assert_eq!(*bytes, txs[i].as_slice());
    }
});
