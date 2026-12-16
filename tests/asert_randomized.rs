use lolcoin_core::difficulty::{next_target, DifficultyError};

fn random_word(state: &mut u64) -> u64 {
    // Воспроизводимый генератор для тестов, не для криптографии.
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn random_target(state: &mut u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    for chunk in bytes.chunks_exact_mut(8) {
        chunk.copy_from_slice(&random_word(state).to_be_bytes());
    }
    bytes
}

#[test]
fn randomized_targets_and_heights_respect_invariants() {
    let mut state = 0x1234_5678_9abc_def0;
    for _ in 0..100_000 {
        let anchor = random_target(&mut state);
        let limit = random_target(&mut state);
        let height = random_word(&mut state);
        let parent_height = random_word(&mut state);
        let time = random_word(&mut state);
        let parent_time = random_word(&mut state);
        let result = next_target(anchor, limit, height, time, parent_height, parent_time);
        if anchor == [0; 32] || anchor > limit {
            assert_eq!(result, Err(DifficultyError::InvalidTarget));
        } else if parent_height < height {
            assert_eq!(result, Err(DifficultyError::InvalidHeight));
        } else {
            let value = result.unwrap();
            assert!(value > [0; 32] && value <= limit);
        }
    }
}
