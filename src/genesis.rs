//! Первый заголовок локальной Devnet. Не используется в Mainnet.

use crate::block::{BlockHeader, HASH_SIZE};
use crate::consensus::{DifficultyAnchor, Target};

/// Лёгкая начальная сложность: примерно 256 попыток на блок.
/// ASERT применяется к последующим блокам без замены алгоритма.
pub const DEVNET_POW_LIMIT: Target = {
    let mut bytes = [255; HASH_SIZE];
    bytes[0] = 0;
    bytes
};

/// Фиксированное время исключает различия между запусками нод.
pub const GENESIS_TIMESTAMP: u64 = 0;
pub const GENESIS_NONCE: u64 = 167;

/// Создаёт один и тот же первый заголовок при каждом запуске.
pub fn genesis_header() -> BlockHeader {
    BlockHeader {
        version: 1,
        previous_hash: [0; HASH_SIZE],
        timestamp: GENESIS_TIMESTAMP,
        nonce: GENESIS_NONCE,
    }
}

/// Начальная точка ASERT для локальной сети.
pub fn devnet_anchor() -> DifficultyAnchor {
    DifficultyAnchor {
        target: DEVNET_POW_LIMIT,
        pow_limit: DEVNET_POW_LIMIT,
        height: 0,
        timestamp: GENESIS_TIMESTAMP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consensus::validate_proof_of_work;

    #[test]
    fn genesis_hash_matches_independent_vector() {
        // Эталон рассчитан отдельно через Python hashlib.
        let expected = [
            0x00, 0xcc, 0x80, 0x9c, 0x3e, 0xfc, 0x6c, 0x60, 0x00, 0x8d, 0xe7, 0xb1, 0x74, 0x8d,
            0x30, 0x6b, 0xe8, 0xca, 0xd1, 0x49, 0xfd, 0xb1, 0x8e, 0x47, 0xcc, 0x0e, 0x94, 0x45,
            0x93, 0xf8, 0xcb, 0x3c,
        ];
        assert_eq!(genesis_header().hash(), expected);
    }

    #[test]
    fn genesis_satisfies_proof_of_work() {
        assert_eq!(
            validate_proof_of_work(genesis_header().hash(), DEVNET_POW_LIMIT, DEVNET_POW_LIMIT),
            Ok(())
        );
    }
}
