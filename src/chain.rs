//! Линейная цепочка заголовков в оперативной памяти.

use crate::block::BlockHeader;
use crate::consensus::DifficultyAnchor;
use crate::consensus::{validate_next_block, validate_proof_of_work, ConsensusError};
use crate::genesis::{devnet_anchor, genesis_header};

/// Максимальное отклонение от времени принимающей ноды.
pub const MAX_FUTURE_SECONDS: u64 = 7200;
pub(crate) const MEDIAN_WINDOW: usize = 11;

/// Проверяет время относительно последних заголовков.
fn validate_time(header: &BlockHeader, history: &[BlockHeader]) -> Result<(), ConsensusError> {
    let start = history.len().saturating_sub(MEDIAN_WINDOW);
    let mut times: Vec<u64> = history[start..].iter().map(|h| h.timestamp).collect();
    times.sort_unstable();
    if header.timestamp <= times[times.len() / 2] {
        return Err(ConsensusError::TimestampTooOld);
    }
    Ok(())
}

/// Пока поддерживается только одна ветка локальной сети.
pub struct Chain {
    expected_genesis: BlockHeader,
    headers: Vec<BlockHeader>,
}

impl Chain {
    /// Создаёт цепочку с проверенным первым заголовком.
    pub fn new() -> Result<Self, ConsensusError> {
        Self::from_genesis(genesis_header())
    }

    /// Старт задаётся конфигурацией всей сети, а не часами отдельного узла.
    /// Одинаковое время и первый подходящий nonce дают одинаковый genesis.
    pub fn with_start_time(start: u64) -> Result<Self, crate::mining::MiningError> {
        use crate::mining::MiningError;

        // Первый блок должен быть строго позже genesis.
        if start == u64::MAX {
            return Err(MiningError::InvalidStartTime);
        }
        if start == 0 {
            return Self::new().map_err(MiningError::Consensus);
        }
        let mut genesis = genesis_header();
        genesis.timestamp = start;
        for nonce in 0..100_000 {
            genesis.nonce = nonce;
            if genesis.hash() <= devnet_anchor().target {
                return Self::from_genesis(genesis).map_err(MiningError::Consensus);
            }
        }
        Err(MiningError::AttemptsExhausted)
    }

    /// Майнер и валидатор должны отсчитывать время от одного genesis.
    pub fn anchor(&self) -> DifficultyAnchor {
        DifficultyAnchor {
            timestamp: self.expected_genesis.timestamp,
            ..devnet_anchor()
        }
    }

    fn from_genesis(genesis: BlockHeader) -> Result<Self, ConsensusError> {
        let anchor = devnet_anchor();
        validate_proof_of_work(genesis.hash(), anchor.target, anchor.pow_limit)?;
        Ok(Self {
            expected_genesis: genesis.clone(),
            headers: vec![genesis],
        })
    }

    /// Genesis имеет высоту 0, поэтому высота на единицу меньше длины.
    pub fn height(&self) -> u64 {
        (self.headers.len() - 1) as u64
    }

    /// Последний заголовок всегда существует: genesis нельзя удалить.
    pub fn tip(&self) -> &BlockHeader {
        &self.headers[self.headers.len() - 1]
    }

    /// Добавляет заголовок только после успешной проверки.
    pub fn append(&mut self, header: BlockHeader) -> Result<(), ConsensusError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.append_at(header, now)
    }

    /// Явное время позволяет воспроизводить тесты без системных часов.
    pub fn append_at(&mut self, header: BlockHeader, now: u64) -> Result<(), ConsensusError> {
        validate_next_block(&header, self.tip(), self.height(), &self.anchor())?;
        validate_time(&header, &self.headers)?;
        if header.timestamp > now.saturating_add(MAX_FUTURE_SECONDS) {
            return Err(ConsensusError::TimestampTooFarInFuture);
        }
        self.headers.push(header);
        Ok(())
    }

    /// Повторно проверяет работу genesis и всех последующих заголовков.
    pub fn validate(&self) -> Result<(), ConsensusError> {
        let anchor = self.anchor();
        if self.headers.first() != Some(&self.expected_genesis) {
            return Err(ConsensusError::WrongGenesis);
        }
        validate_proof_of_work(self.headers[0].hash(), anchor.target, anchor.pow_limit)?;
        for (height, pair) in self.headers.windows(2).enumerate() {
            validate_next_block(&pair[1], &pair[0], height as u64, &anchor)?;
            validate_time(&pair[1], &self.headers[..=height])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mining::mine_next_block;

    #[test]
    fn starts_at_genesis() {
        let chain = Chain::new().unwrap();
        assert_eq!(chain.height(), 0);
        assert_eq!(chain.tip(), &genesis_header());
    }

    #[test]
    fn mines_and_appends_three_headers() {
        let mut chain = Chain::new().unwrap();
        for height in 1..=3 {
            let header = mine_next_block(
                chain.tip(),
                chain.height(),
                height * 60,
                &devnet_anchor(),
                100_000,
            )
            .unwrap();
            chain.append(header).unwrap();
            assert_eq!(chain.height(), height);
        }
        assert_eq!(chain.validate(), Ok(()));
    }

    #[test]
    fn rejects_wrong_parent_without_mutating_chain() {
        let mut chain = Chain::new().unwrap();
        let mut header = genesis_header();
        header.previous_hash = chain.tip().hash();
        header.previous_hash[0] ^= 1;
        assert_eq!(chain.append(header), Err(ConsensusError::WrongParent));
        assert_eq!(chain.height(), 0);
        assert_eq!(chain.tip(), &genesis_header());
    }

    #[test]
    fn rejects_substituted_genesis() {
        let mut chain = Chain::new().unwrap();
        chain.headers[0].nonce ^= 1;
        assert_eq!(chain.validate(), Err(ConsensusError::WrongGenesis));
    }

    #[test]
    fn detects_corrupted_parent_link() {
        let mut chain = Chain::new().unwrap();
        let header = mine_next_block(chain.tip(), 0, 60, &devnet_anchor(), 100_000).unwrap();
        chain.append_at(header, 60).unwrap();
        chain.headers[1].previous_hash[0] ^= 1;
        assert_eq!(chain.validate(), Err(ConsensusError::WrongParent));
    }
}
