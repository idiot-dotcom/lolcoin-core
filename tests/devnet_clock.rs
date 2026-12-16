use lolcoin_core::chain::Chain;
use lolcoin_core::difficulty::next_target;
use lolcoin_core::genesis::{devnet_anchor, DEVNET_POW_LIMIT};
use lolcoin_core::mining::mine_next_block;

const START: u64 = 1_800_000_000;

#[test]
fn fast_first_block_increases_difficulty() {
    let mut chain = Chain::new().unwrap();
    let anchor = devnet_anchor();
    let first = mine_next_block(chain.tip(), 0, START + 30, &anchor, 100_000).unwrap();
    chain.append_at(first, START + 30).unwrap();
    let limit = DEVNET_POW_LIMIT;
    let actual = next_target(limit, limit, 0, anchor.timestamp, 1, START + 30).unwrap();
    let expected = next_target(limit, limit, 0, 0, 1, 30).unwrap();
    assert_eq!(actual, expected);
    assert!(actual < limit);
}
