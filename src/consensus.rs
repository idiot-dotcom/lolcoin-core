//! Проверка Proof of Work для локального прототипа.

use crate::block::{BlockHeader, HASH_SIZE};
use crate::difficulty::{next_target, DifficultyError};

pub type Target = [u8; HASH_SIZE];

/// Параметры задаются доверенной конфигурацией сети, а не майнером.
#[derive(Debug, Clone, Copy)]
pub struct DifficultyAnchor {
    pub target: Target,
    pub pow_limit: Target,
    pub height: u64,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsensusError {
    InvalidTarget,
    InsufficientWork,
    WrongParent,
    UnsupportedVersion,
    TimestampTooOld,
    TimestampTooFarInFuture,
    WrongGenesis,
    Difficulty(DifficultyError),
}

/// Target должен быть положительным и не превышать лимит сети.
pub fn validate_target(target: Target, pow_limit: Target) -> Result<(), ConsensusError> {
    if target == [0; HASH_SIZE] || target > pow_limit {
        return Err(ConsensusError::InvalidTarget);
    }
    Ok(())
}

/// Проверяет хеш как 256-битное беззнаковое число.
/// Big-endian позволяет сравнивать массивы байтов напрямую.
pub fn validate_proof_of_work(
    hash: Target,
    target: Target,
    pow_limit: Target,
) -> Result<(), ConsensusError> {
    validate_target(target, pow_limit)?;
    if hash > target {
        return Err(ConsensusError::InsufficientWork);
    }
    Ok(())
}

/// Проверяет связь заголовков и работу относительно ожидаемого ASERT target.
/// Родитель и его высота должны быть получены из уже проверенной цепочки.
/// Время проверяет Chain::append. Транзакции и выбор ветки пока не реализованы.
pub fn validate_next_block(
    header: &BlockHeader,
    parent: &BlockHeader,
    parent_height: u64,
    anchor: &DifficultyAnchor,
) -> Result<(), ConsensusError> {
    if header.version != 1 {
        return Err(ConsensusError::UnsupportedVersion);
    }
    if header.previous_hash != parent.hash() {
        return Err(ConsensusError::WrongParent);
    }

    // Сложность вычисляет сама нода из истории проверенной цепочки.
    let expected_target = next_target(
        anchor.target,
        anchor.pow_limit,
        anchor.height,
        anchor.timestamp,
        parent_height,
        parent.timestamp,
    )
    .map_err(ConsensusError::Difficulty)?;

    validate_proof_of_work(header.hash(), expected_target, anchor.pow_limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(value: u8) -> Target {
        let mut bytes = [0; HASH_SIZE];
        bytes[HASH_SIZE - 1] = value;
        bytes
    }

    #[test]
    fn accepts_hash_below_target() {
        assert_eq!(
            validate_proof_of_work(number(9), number(10), number(20)),
            Ok(())
        );
    }

    #[test]
    fn accepts_hash_equal_to_target() {
        assert_eq!(
            validate_proof_of_work(number(10), number(10), number(20)),
            Ok(())
        );
    }

    #[test]
    fn rejects_hash_above_target() {
        assert_eq!(
            validate_proof_of_work(number(11), number(10), number(20)),
            Err(ConsensusError::InsufficientWork)
        );
    }

    #[test]
    fn rejects_zero_target() {
        assert_eq!(
            validate_target(number(0), number(20)),
            Err(ConsensusError::InvalidTarget)
        );
    }

    #[test]
    fn rejects_target_above_limit() {
        assert_eq!(
            validate_target(number(21), number(20)),
            Err(ConsensusError::InvalidTarget)
        );
    }

    fn parent() -> BlockHeader {
        BlockHeader {
            version: 1,
            previous_hash: [0; HASH_SIZE],
            timestamp: 100,
            nonce: 0,
        }
    }

    fn anchor(target: Target) -> DifficultyAnchor {
        DifficultyAnchor {
            target,
            pow_limit: [255; HASH_SIZE],
            height: 0,
            timestamp: 100,
        }
    }

    #[test]
    fn rejects_wrong_parent_hash() {
        let parent = parent();
        let mut child = parent.clone();
        child.previous_hash = parent.hash();
        child.previous_hash[0] ^= 1;
        assert_eq!(
            validate_next_block(&child, &parent, 0, &anchor([255; HASH_SIZE])),
            Err(ConsensusError::WrongParent)
        );
    }

    #[test]
    fn accepts_linked_header_at_maximum_target() {
        let parent = parent();
        let mut child = parent.clone();
        child.previous_hash = parent.hash();
        child.timestamp = 160;
        assert_eq!(
            validate_next_block(&child, &parent, 0, &anchor([255; HASH_SIZE])),
            Ok(())
        );
    }

    #[test]
    fn rejects_header_when_asert_target_is_below_hash() {
        let parent = parent();
        let mut child = parent.clone();
        child.previous_hash = parent.hash();
        child.timestamp = 160;
        assert!(child.hash() > number(1));
        assert_eq!(
            validate_next_block(&child, &parent, 0, &anchor(number(1))),
            Err(ConsensusError::InsufficientWork)
        );
    }
}
