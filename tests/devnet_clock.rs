use lolcoin_core::chain::Chain;
use lolcoin_core::consensus::ConsensusError::WrongParent;
use lolcoin_core::difficulty::next_target;
use lolcoin_core::genesis::DEVNET_POW_LIMIT;
use lolcoin_core::mining::mine_next_block;

const START: u64 = 1_800_000_000;

#[test]
fn fast_first_block_increases_difficulty() {
    let mut chain = Chain::with_start_time(START).unwrap();
    let anchor = chain.anchor();
    let first = mine_next_block(chain.tip(), 0, START + 30, &anchor, 100_000).unwrap();
    chain.append_at(first, START + 30).unwrap();
    let limit = DEVNET_POW_LIMIT;
    let actual = next_target(limit, limit, 0, anchor.timestamp, 1, START + 30).unwrap();
    let expected = next_target(limit, limit, 0, 0, 1, 30).unwrap();
    assert_eq!(actual, expected);
    assert!(actual < limit);
    let second = mine_next_block(chain.tip(), 1, START + 60, &anchor, 100_000).unwrap();
    chain.append_at(second, START + 60).unwrap();
    chain.validate().unwrap();
}

#[test]
fn shared_epoch_is_deterministic_and_isolates_networks() {
    let mut chain = Chain::with_start_time(START).unwrap();
    let peer = Chain::with_start_time(START).unwrap();
    assert_eq!(chain.tip(), peer.tip());
    assert_eq!(chain.anchor().timestamp, START);
    let old = Chain::new().unwrap();
    assert_eq!(old.tip(), Chain::with_start_time(0).unwrap().tip());
    let header = mine_next_block(old.tip(), 0, START + 60, &old.anchor(), 100_000).unwrap();
    assert_eq!(chain.append_at(header, START + 60), Err(WrongParent));
    assert_eq!(chain.height(), 0);
}
