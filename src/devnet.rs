//! Отдельная Devnet v1. Время отсчитывается от синтетического Genesis.

pub mod v2;

use crate::chain::{MAX_FUTURE_SECONDS, MEDIAN_WINDOW};
use crate::consensus::{validate_proof_of_work, ConsensusError};
use crate::difficulty::next_target;
use crate::genesis::{devnet_anchor, DEVNET_POW_LIMIT, GENESIS_TIMESTAMP};
use crate::policy::SpendContext;
use crate::transfer::{Coin, OutPoint, Utxos};
use crate::wire::{apply_body, merkle_root, Transaction, BLOCK_LIMIT, HEADER_SIZE};
use sha2::{Digest, Sha256};

type Hash = [u8; 32];

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Consensus(ConsensusError),
    Body(crate::wire::Error),
    AttemptsExhausted,
    Size,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u32,
    pub previous_hash: Hash,
    pub root: Hash,
    pub timestamp: u64,
    pub nonce: u64,
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_SIZE] {
        let mut bytes = [0; HEADER_SIZE];
        bytes[..4].copy_from_slice(&self.version.to_be_bytes());
        bytes[4..36].copy_from_slice(&self.previous_hash);
        bytes[36..68].copy_from_slice(&self.root);
        bytes[68..76].copy_from_slice(&self.timestamp.to_be_bytes());
        bytes[76..].copy_from_slice(&self.nonce.to_be_bytes());
        bytes
    }

    fn decode(bytes: &[u8; HEADER_SIZE]) -> Self {
        // Границы полей гарантированы фиксированной длиной массива.
        Self {
            version: u32::from_be_bytes(bytes[..4].try_into().unwrap()),
            previous_hash: bytes[4..36].try_into().unwrap(),
            root: bytes[36..68].try_into().unwrap(),
            timestamp: u64::from_be_bytes(bytes[68..76].try_into().unwrap()),
            nonce: u64::from_be_bytes(bytes[76..].try_into().unwrap()),
        }
    }

    pub fn hash(&self) -> Hash {
        Sha256::digest(self.encode()).into()
    }

    fn mine(mut self, target: Hash, attempts: u64) -> Result<Self, Error> {
        for nonce in 0..attempts {
            self.nonce = nonce;
            if self.hash() <= target {
                return Ok(self);
            }
        }
        Err(Error::AttemptsExhausted)
    }
}

pub struct Chain {
    network: Hash,
    headers: Vec<Header>,
    coins: Utxos,
}

impl Chain {
    pub fn new() -> Result<Self, Error> {
        // Корень пустого дерева зависит только от домена и нулевого счётчика.
        let genesis = Header {
            version: 1,
            previous_hash: [0; 32],
            root: merkle_root([0; 32], &[]).map_err(Error::Body)?,
            timestamp: GENESIS_TIMESTAMP,
            nonce: 0,
        }
        .mine(DEVNET_POW_LIMIT, 100_000)?;
        Ok(Self {
            network: genesis.hash(),
            headers: vec![genesis],
            coins: Utxos::new(),
        })
    }

    pub fn network_id(&self) -> Hash {
        self.network
    }

    pub fn height(&self) -> u64 {
        (self.headers.len() - 1) as u64
    }

    pub fn tip(&self) -> &Header {
        self.headers.last().expect("genesis is always present")
    }

    pub fn utxos(&self) -> &Utxos {
        &self.coins
    }

    /// Median time of accepted headers, excluding any candidate.
    /// Для короткой истории сохраняем верхнюю медиану Devnet v1.
    pub fn median_time_past(&self) -> u64 {
        Self::median(&self.headers)
    }

    fn median(headers: &[Header]) -> u64 {
        let start = headers.len().saturating_sub(MEDIAN_WINDOW);
        let mut times: Vec<_> = headers[start..].iter().map(|h| h.timestamp).collect();
        times.sort_unstable();
        times[times.len() / 2]
    }

    pub(crate) fn context_for_coin(&self, coin: &Coin) -> SpendContext {
        SpendContext {
            created_at: coin.height,
            coinbase: coin.coinbase,
            spend_height: self.height() + 1,
            previous_mtp: self.median_time_past(),
        }
    }

    /// Read-only preview for a confirmed output at the next height.
    /// Условия DRAFT1 не входят в правила приёма блока v1.
    pub fn spend_context(&self, point: &OutPoint) -> Option<SpendContext> {
        let coin = self.coins.get(point)?;
        Some(self.context_for_coin(coin))
    }

    fn target(&self) -> Result<Hash, Error> {
        Self::target_at(self.height(), self.tip())
    }

    fn target_at(height: u64, tip: &Header) -> Result<Hash, Error> {
        let anchor = devnet_anchor();
        next_target(
            anchor.target,
            anchor.pow_limit,
            anchor.height,
            anchor.timestamp,
            height,
            tip.timestamp,
        )
        .map_err(|e| Error::Consensus(ConsensusError::Difficulty(e)))
    }

    /// Собирает кандидата без изменения цепочки. Приём всегда проверяет его заново.
    pub fn mine_candidate(
        &self,
        time: u64,
        txs: &[Transaction],
        attempts: u64,
    ) -> Result<Vec<u8>, Error> {
        if txs.is_empty() || txs.len() > (BLOCK_LIMIT - HEADER_SIZE - 4) / 58 {
            return Err(Error::Size);
        }
        let mut block = vec![0; HEADER_SIZE];
        block.extend_from_slice(&(txs.len() as u32).to_be_bytes());
        let mut ranges = Vec::with_capacity(txs.len());
        for tx in txs {
            let start = block.len();
            let bytes = tx.encode().map_err(Error::Body)?;
            if bytes.len() > BLOCK_LIMIT - start {
                return Err(Error::Size);
            }
            block.extend_from_slice(&bytes);
            ranges.push(start..block.len());
        }
        let raw: Vec<_> = ranges.into_iter().map(|range| &block[range]).collect();
        let header = Header {
            version: 1,
            previous_hash: self.tip().hash(),
            root: merkle_root(self.network, &raw).map_err(Error::Body)?,
            timestamp: time,
            nonce: 0,
        }
        .mine(self.target()?, attempts)?;
        block[..HEADER_SIZE].copy_from_slice(&header.encode());
        Ok(block)
    }

    /// Время now задаётся локальными часами узла или тестовым стендом.
    pub fn append_at(&mut self, block: &[u8], now: u64) -> Result<u128, Error> {
        let header = self.check_header(block, now, 1)?;
        let body = &block[HEADER_SIZE..];
        let height = self.height() + 1;
        let result = apply_body(self.network, height, header.root, body, &mut self.coins);
        let fees = result.map_err(Error::Body)?;
        self.headers.push(header);
        Ok(fees)
    }

    fn check_header(&self, block: &[u8], now: u64, version: u32) -> Result<Header, Error> {
        Self::verify_header(&self.headers, self.height(), block, now, version).map(|(h, _)| h)
    }

    fn verify_header(
        recent: &[Header],
        height: u64,
        block: &[u8],
        now: u64,
        version: u32,
    ) -> Result<(Header, Hash), Error> {
        use ConsensusError::*;

        if block.len() > BLOCK_LIMIT {
            return Err(Error::Size);
        }
        let (bytes, _) = block
            .split_first_chunk::<HEADER_SIZE>()
            .ok_or(Error::Size)?;
        let header = Header::decode(bytes);
        if header.version != version {
            return Err(Error::Consensus(UnsupportedVersion));
        }
        let parent = recent.last().ok_or(Error::Size)?;
        if header.previous_hash != parent.hash() {
            return Err(Error::Consensus(WrongParent));
        }
        let target = Self::target_at(height, parent)?;
        validate_proof_of_work(header.hash(), target, DEVNET_POW_LIMIT)
            .map_err(Error::Consensus)?;
        if header.timestamp <= Self::median(recent) {
            return Err(Error::Consensus(TimestampTooOld));
        }
        if header.timestamp > now.saturating_add(MAX_FUTURE_SECONDS) {
            return Err(Error::Consensus(TimestampTooFarInFuture));
        }
        Ok((header, target))
    }
}
