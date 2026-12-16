#![no_main]

use libfuzzer_sys::fuzz_target;
use lolcoin_core::difficulty::{next_target, DifficultyError};

type Input = ([u8; 32], [u8; 32], u64, u64, u64, u64);

fuzz_target!(|input: Input| {
    let (base, limit, h, t, height, time) = input;
    let result = next_target(base, limit, h, t, height, time);
    if base == [0; 32] || base > limit {
        assert_eq!(result, Err(DifficultyError::InvalidTarget));
    } else if height < h {
        assert_eq!(result, Err(DifficultyError::InvalidHeight));
    } else {
        let value = result.unwrap();
        assert!(value > [0; 32] && value <= limit);
        // Перенос начала отсчёта высот не должен менять сложность.
        assert_eq!(next_target(base, limit, 0, t, height - h, time), result);
    }
});
