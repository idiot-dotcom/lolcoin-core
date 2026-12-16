use lolcoin_core::chain::Chain;
use lolcoin_core::mining::{mine_next_block, MiningError};

#[test]
fn rejects_epoch_without_a_successor() {
    assert!(matches!(
        Chain::with_start_time(u64::MAX),
        Err(MiningError::InvalidStartTime)
    ));
}

#[test]
fn last_representable_successor_is_accepted() {
    let mut chain = Chain::with_start_time(u64::MAX - 1).unwrap();
    let first = mine_next_block(chain.tip(), 0, u64::MAX, &chain.anchor(), 100_000).unwrap();
    chain.append_at(first, u64::MAX).unwrap();
    assert_eq!(chain.height(), 1);
    chain.validate().unwrap();
}
