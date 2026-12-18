//! Revalidate a finite stream of draft blocks against a trusted local checkpoint.
//! Поток начинается с блока 1. Genesis создаётся из параметров сети.

use super::{Chain, Error, Hash, BLOCK_LIMIT, HEADER_SIZE};
use std::io::{self, Read};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub network: Hash,
    pub height: u64,
    pub tip: Hash,
}

#[derive(Debug)]
pub enum ReplayError {
    Genesis(Error),
    Network,
    Read { height: u64, source: io::Error },
    Size { height: u64, bytes: usize },
    Invalid { height: u64, source: Error },
    Trailing,
    Tip,
}

impl Chain {
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            network: self.history.network_id(),
            height: self.history.height(),
            tip: self.tip().hash(),
        }
    }

    /// Read u32 big-endian lengths and complete blocks, without a UTXO cache.
    /// Use an independently trusted checkpoint and a finite reader, not a socket.
    /// Возвращаем только полностью проверенную цепочку. Частичный результат недоступен.
    pub fn replay(
        mut input: impl Read,
        expected: Checkpoint,
        now: u64,
    ) -> Result<Self, ReplayError> {
        let mut chain = Self::new().map_err(ReplayError::Genesis)?;
        if chain.history.network_id() != expected.network {
            return Err(ReplayError::Network);
        }
        let mut block = Vec::new();
        for height in 1..=expected.height {
            let read_error = |source| ReplayError::Read { height, source };
            let mut length = [0; 4];
            input.read_exact(&mut length).map_err(read_error)?;
            let bytes = u32::from_be_bytes(length) as usize;
            // Не выделяем память по непроверенной длине из хранилища.
            if !(HEADER_SIZE..=BLOCK_LIMIT).contains(&bytes) {
                return Err(ReplayError::Size { height, bytes });
            }
            block.resize(bytes, 0);
            input.read_exact(&mut block).map_err(read_error)?;
            chain
                .append_at(&block, now)
                .map_err(|source| ReplayError::Invalid { height, source })?;
        }
        // Only a clean EOF is acceptable, including after the last record.
        let mut extra = [0];
        loop {
            match input.read(&mut extra) {
                Ok(0) => break,
                Ok(_) => return Err(ReplayError::Trailing),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(source) => {
                    return Err(ReplayError::Read {
                        height: expected.height.saturating_add(1),
                        source,
                    });
                }
            }
        }
        if chain.tip().hash() != expected.tip {
            return Err(ReplayError::Tip);
        }
        Ok(chain)
    }
}
