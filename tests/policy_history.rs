use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::chain::MAX_FUTURE_SECONDS;
use lolcoin_core::consensus::ConsensusError;
use lolcoin_core::devnet::{Chain, Error};
use lolcoin_core::mempool::{Error as PoolError, Mempool};
use lolcoin_core::policy::{Error as LockError, Locks, Policy, Proof, SpendContext};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::policy_signing::{Error as SignError, Input, Output as Pay, Signing};
use lolcoin_core::transfer::{OutPoint, Output, Transfer};
use lolcoin_core::wire::Transaction;
use lolcoin_core::BLOCK_SUBSIDY;

fn key() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}

fn output(amount: u64) -> Output {
    Output {
        owner: key().verifying_key().to_bytes(),
        amount,
    }
}

fn candidate(chain: &Chain, time: u64) -> Vec<u8> {
    let reward = Transaction::Coinbase(chain.height() + 1, vec![output(BLOCK_SUBSIDY)]);
    chain.mine_candidate(time, &[reward], 100_000).unwrap()
}

fn advance(chain: &mut Chain, time: u64) {
    let block = candidate(chain, time);
    assert_eq!(chain.append_at(&block, time), Ok(0));
}

fn fixture(height: u64) -> (Chain, OutPoint) {
    let mut chain = Chain::new().unwrap();
    advance(&mut chain, 60);
    let point = *chain.utxos().keys().next().unwrap();
    for h in 2..=height {
        advance(&mut chain, h * 60);
    }
    (chain, point)
}

fn shared(chain: &Chain, pool: &Mempool, point: &OutPoint) -> SpendContext {
    let confirmed = chain.spend_context(point).unwrap();
    let queued = pool.spend_context(chain, point).unwrap().unwrap();
    assert_eq!(confirmed, queued);
    confirmed
}

#[test]
fn median_uses_accepted_history_and_rolls_over_at_eleven() {
    let mut chain = Chain::new().unwrap();
    assert_eq!(chain.median_time_past(), 0);
    // На чётной длине начального окна берётся верхняя медиана.
    for height in 1..=1000 {
        advance(&mut chain, height * 60);
        let expected = height - height.min(10) / 2;
        assert_eq!(chain.median_time_past(), expected * 60);
    }
}

#[test]
fn candidate_clock_cannot_unlock_a_signed_spend() {
    let (mut chain, point) = fixture(100);
    let mut pool = Mempool::new(&chain, 1000);
    let coin = chain.utxos()[&point];
    let locks = Locks {
        min_height: Some(101),
        min_mtp: Some(5820),
    };
    // Условие DRAFT1 задаётся тестом, выход v1 хранит только один ключ.
    let condition = Condition::new(&Policy {
        keys: &[coin.output.owner],
        threshold: 1,
        locks,
    })
    .unwrap();
    let previous = Pay {
        amount: coin.output.amount,
        condition: &condition,
    };
    let inputs = [Input { point, previous }];
    let signing = Signing::new(chain.network_id(), &inputs, &[previous]).unwrap();
    let message = signing.message(0).unwrap();
    let proofs = [Proof {
        index: 0,
        signature: key().sign(&message).to_bytes(),
    }];
    let locked = Err(SignError::Policy(LockError::TimeLocked));
    let initial = shared(&chain, &pool, &point);
    assert_eq!(initial.previous_mtp, 5700);
    assert_eq!(signing.verify(0, initial, &proofs), locked);

    let latest = 6060 + MAX_FUTURE_SECONDS;
    let rejected = candidate(&chain, latest + 1);
    let snapshot = chain.utxos().clone();
    let error = Error::Consensus(ConsensusError::TimestampTooFarInFuture);
    assert_eq!(chain.append_at(&rejected, 6060), Err(error));
    assert_eq!(chain.utxos(), &snapshot);
    assert_eq!(shared(&chain, &pool, &point), initial);

    let accepted = candidate(&chain, latest);
    assert_eq!(shared(&chain, &pool, &point), initial);
    assert_eq!(chain.append_at(&accepted, 6060), Ok(0));
    let stale = pool.spend_context(&chain, &point);
    assert_eq!(stale, Err(PoolError::StaleTip));
    assert!(pool.refresh(&chain).is_empty());
    let after = shared(&chain, &pool, &point);
    assert_eq!(after.previous_mtp, 5760);
    assert_eq!(signing.verify(0, after, &proofs), locked);

    // Время следующего блока меньше пика, но больше предыдущей медианы.
    advance(&mut chain, 6120);
    assert!(pool.refresh(&chain).is_empty());
    let ready = shared(&chain, &pool, &point);
    assert_eq!(ready.previous_mtp, 5820);
    assert_eq!(signing.verify(0, ready, &proofs), Ok(()));
}

#[test]
fn maturity_and_combined_locks_match_at_the_same_tip() {
    let (mut chain, point) = fixture(99);
    let mut pool = Mempool::new(&chain, 1000);
    let locks = Locks {
        min_height: Some(101),
        min_mtp: Some(5700),
    };
    let early = shared(&chain, &pool, &point);
    assert_eq!(early.spend_height - early.created_at, 99);
    assert_eq!(locks.check(early), Err(LockError::Immature));
    advance(&mut chain, 6000);
    assert!(pool.refresh(&chain).is_empty());
    let ctx = shared(&chain, &pool, &point);
    assert_eq!(ctx.spend_height - ctx.created_at, 100);
    for height in 100..=102 {
        for time in 5699..=5701 {
            let rule = Locks {
                min_height: Some(height),
                min_mtp: Some(time),
            };
            assert_eq!(rule.check(ctx).is_ok(), height <= 101 && time <= 5700);
        }
    }
}

#[test]
fn unconfirmed_parent_and_reserved_input_previews_are_read_only() {
    let (chain, point) = fixture(100);
    let mut pool = Mempool::new(&chain, 1000);
    let tx = Transfer {
        version: 1,
        inputs: vec![point],
        outputs: vec![output(BLOCK_SUBSIDY - 1)],
    };
    let coin = &chain.utxos()[&point];
    let msg = tx.signature_message(chain.network_id(), 0, coin).unwrap();
    let signed = Transaction::Regular(tx, vec![key().sign(&msg).to_bytes()]);
    let bytes = signed.encode().unwrap();
    let txid = pool.admit(&chain, &bytes).unwrap();
    let child = OutPoint { txid, index: 0 };
    let snapshot = chain.utxos().clone();
    let conflict = pool.spend_context(&chain, &point);
    assert_eq!(conflict, Err(PoolError::Conflict));
    assert_eq!(chain.spend_context(&child), None);
    let ctx = pool.spend_context(&chain, &child).unwrap().unwrap();
    assert!(!ctx.coinbase);
    assert_eq!(ctx.created_at, 101);
    assert_eq!(ctx.spend_height, 101);
    assert_eq!(ctx.previous_mtp, 5700);
    let missing = OutPoint { txid, index: 1 };
    assert_eq!(pool.spend_context(&chain, &missing), Ok(None));
    let locks = Locks {
        min_height: Some(102),
        min_mtp: None,
    };
    assert_eq!(locks.check(ctx), Err(LockError::HeightLocked));
    assert_eq!(chain.utxos(), &snapshot);
    assert_eq!(pool.used_bytes(), bytes.len());
    let selected = pool.select(&chain, 1000).unwrap();
    assert_eq!(selected, vec![bytes.as_slice()]);
}
