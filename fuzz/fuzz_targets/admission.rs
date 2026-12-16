#![no_main]

use libfuzzer_sys::fuzz_target;
use lolcoin_core::chain::{Chain, MAX_FUTURE_SECONDS};
use lolcoin_core::consensus::ConsensusError;
use lolcoin_core::mining::mine_next_block;

fuzz_target!(|input: &[u8]| {
    let mut chain = Chain::new().unwrap();
    let mut history = vec![0u64];

    // Ограничиваем длину сценария и стоимость майнинга.
    for &mode in input.iter().take(32) {
        let parent = chain.tip().clone();
        let height = chain.height();
        let mut times = history[history.len().saturating_sub(11)..].to_vec();
        times.sort_unstable();
        let median = times[times.len() / 2];
        let timestamp = match mode % 5 {
            1 => median,
            2 => parent.timestamp + 7201,
            3 => median + 1,
            _ => parent.timestamp + 60,
        };
        let now = if mode % 5 == 2 { parent.timestamp } else { timestamp };
        let Ok(mut block) = mine_next_block(
            &parent, height, timestamp, &chain.anchor(), 4096,
        ) else {
            continue;
        };
        let expected = match mode % 5 {
            1 => Err(ConsensusError::TimestampTooOld),
            2 => Err(ConsensusError::TimestampTooFarInFuture),
            4 => {
                block.previous_hash[0] ^= 1;
                Err(ConsensusError::WrongParent)
            }
            _ => Ok(()),
        };
        assert_eq!(chain.append_at(block.clone(), now), expected);
        if expected.is_ok() {
            history.push(timestamp);
            assert_eq!(chain.tip(), &block);
        } else {
            assert_eq!(chain.tip(), &parent);
        }
        assert_eq!(chain.height(), (history.len() - 1) as u64);
        assert!(chain.tip().timestamp <= now.saturating_add(MAX_FUTURE_SECONDS));
        chain.validate().unwrap();
    }
});
