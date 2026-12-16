#![no_main]

use libfuzzer_sys::fuzz_target;
use lolcoin_core::block::BlockHeader;
use lolcoin_core::chain::{Chain, MAX_FUTURE_SECONDS};
use lolcoin_core::genesis::DEVNET_POW_LIMIT;
use lolcoin_core::mining::mine_next_block;
use std::sync::OnceLock;

static FIRST: OnceLock<BlockHeader> = OnceLock::new();

fuzz_target!(|input: (u8, u64, u64, u64)| {
    let (mode, time, nonce, now) = input;
    let mut chain = Chain::new().unwrap();
    let parent = chain.tip().clone();
    // Часть входов сохраняет корректный PoW и доходит до проверки времени.
    let mut block = FIRST
        .get_or_init(|| mine_next_block(&parent, 0, 7201, &chain.anchor(), 100_000).unwrap())
        .clone();
    match mode % 4 {
        1 => block.previous_hash[0] ^= 1,
        2 => block.version = 0,
        3 => {
            block.timestamp = time;
            block.nonce = nonce;
        }
        _ => {}
    }
    let valid = block.version == 1
        && block.previous_hash == parent.hash()
        && block.hash() <= DEVNET_POW_LIMIT
        && block.timestamp > 0
        && block.timestamp.saturating_sub(now) <= MAX_FUTURE_SECONDS;
    assert_eq!(chain.append_at(block.clone(), now).is_ok(), valid);
    assert_eq!(chain.height(), u64::from(valid));
    assert_eq!(chain.tip(), if valid { &block } else { &parent });
    chain.validate().unwrap();
});
