//! Ограниченный перебор nonce для локальной сети.

use crate::block::BlockHeader;
use crate::consensus::{validate_target, ConsensusError, DifficultyAnchor};
use crate::difficulty::next_target;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiningError {
    Consensus(ConsensusError),
    AttemptsExhausted,
    InvalidStartTime,
}

/// Ищет заголовок с хешем не выше ожидаемого ASERT target.
/// Родитель должен принадлежать проверенной цепочке.
/// Время проверяется при добавлении в цепочку. Якорь берите из Chain::anchor().
pub fn mine_next_block(
    parent: &BlockHeader,
    parent_height: u64,
    timestamp: u64,
    anchor: &DifficultyAnchor,
    max_attempts: u64,
) -> Result<BlockHeader, MiningError> {
    let target = next_target(
        anchor.target,
        anchor.pow_limit,
        anchor.height,
        anchor.timestamp,
        parent_height,
        parent.timestamp,
    )
    .map_err(|error| MiningError::Consensus(ConsensusError::Difficulty(error)))?;

    validate_target(target, anchor.pow_limit).map_err(MiningError::Consensus)?;

    let mut candidate = BlockHeader {
        version: 1,
        previous_hash: parent.hash(),
        timestamp,
        nonce: 0,
    };

    // Ограничение попыток предотвращает бесконечный цикл.
    // Target вычисляется один раз: он не зависит от nonce кандидата.
    for nonce in 0..max_attempts {
        candidate.nonce = nonce;
        if candidate.hash() <= target {
            return Ok(candidate);
        }
    }

    Err(MiningError::AttemptsExhausted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consensus::validate_next_block;
    use crate::genesis::{devnet_anchor, genesis_header};

    #[test]
    fn mined_header_passes_consensus_validation() {
        let parent = genesis_header();
        let anchor = devnet_anchor();
        let child = mine_next_block(&parent, 0, 60, &anchor, 100_000)
            .expect("devnet header should be mined within the attempt limit");
        assert_eq!(validate_next_block(&child, &parent, 0, &anchor), Ok(()));
    }

    #[test]
    fn zero_attempts_returns_error() {
        assert_eq!(
            mine_next_block(&genesis_header(), 0, 60, &devnet_anchor(), 0),
            Err(MiningError::AttemptsExhausted)
        );
    }

    #[test]
    fn invalid_anchor_returns_consensus_error() {
        let mut anchor = devnet_anchor();
        anchor.target = [0; 32];
        assert!(matches!(
            mine_next_block(&genesis_header(), 0, 60, &anchor, 100),
            Err(MiningError::Consensus(_))
        ));
    }
}
