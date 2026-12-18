#![no_main]

use libfuzzer_sys::fuzz_target;
use lolcoin_core::block::BlockHeader;
use lolcoin_core::chain::{Chain, MAX_FUTURE_SECONDS};
use lolcoin_core::genesis::DEVNET_POW_LIMIT;
use lolcoin_core::mining::mine_next_block;
use std::sync::OnceLock;

// Подготавливаем цепочку один раз. Нужны случаи до и после заполнения окна MTP.
static HEADERS: OnceLock<Vec<BlockHeader>> = OnceLock::new();

fn history() -> Vec<BlockHeader> {
    let mut chain = Chain::new().unwrap();
    let mut headers = vec![chain.tip().clone()];
    for height in 1..=14 {
        let time = height * 60;
        let next = mine_next_block(chain.tip(), height - 1, time, &chain.anchor(), 100_000).unwrap();
        chain.append_at(next.clone(), time).unwrap();
        headers.push(next);
    }
    headers
}

fuzz_target!(|input: (u8, u8, u64, u64, u64)| {
    let (depth, mode, time, nonce, now) = input;
    let history = HEADERS.get_or_init(history);
    let height = usize::from(depth % 14);
    let mut chain = Chain::new().unwrap();
    for header in history.iter().skip(1).take(height) {
        chain.append_at(header.clone(), header.timestamp).unwrap();
    }
    let parent = chain.tip().clone();
    let mut candidate = history[height + 1].clone();
    // В возрастающем ряду медиана последних 11 равна элементу на пять позиций назад.
    let median = history[height - (height / 2).min(5)].timestamp;
    match mode % 5 {
        1 => candidate.previous_hash[0] ^= 1,
        2 => candidate.version = 2,
        3 => {
            candidate.timestamp = time;
            candidate.nonce = nonce;
        }
        4 => {
            candidate.timestamp = median;
            candidate.nonce = nonce;
        }
        _ => {}
    }
    // Родители строго на графике, поэтому ожидаемый порог известен без вызова ASERT.
    let valid = candidate.version == 1
        && candidate.previous_hash == parent.hash()
        && candidate.timestamp > median
        && candidate.timestamp.saturating_sub(now) <= MAX_FUTURE_SECONDS
        && candidate.hash() <= DEVNET_POW_LIMIT;
    assert_eq!(chain.append_at(candidate.clone(), now).is_ok(), valid);
    assert_eq!(chain.height(), height as u64 + u64::from(valid));
    assert_eq!(chain.tip(), if valid { &candidate } else { &parent });
    chain.validate().unwrap();
});
