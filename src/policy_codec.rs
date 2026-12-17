//! Черновой кодек условий выхода. Не входит в формат транзакций Devnet v1.

use crate::policy::{Locks, Policy};
use crate::transfer::key;

pub const MAX_KEYS: usize = 16;
const VERSION: u8 = 1;
const HEADER: usize = 19;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Length,
    Version,
    Count,
    Threshold,
    ZeroLock,
    KeyOrder,
    InvalidKey,
}

#[derive(Debug)]
pub struct Condition {
    keys: Vec<[u8; 32]>,
    threshold: usize,
    locks: Locks,
}

fn check_counts(count: usize, threshold: usize) -> Result<(), Error> {
    if !(1..=MAX_KEYS).contains(&count) {
        return Err(Error::Count);
    }
    if !(1..=count).contains(&threshold) {
        return Err(Error::Threshold);
    }
    Ok(())
}

impl Condition {
    pub fn new(policy: &Policy<'_>) -> Result<Self, Error> {
        let Policy {
            keys,
            threshold,
            locks,
        } = *policy;
        check_counts(keys.len(), threshold)?;
        if locks.min_height == Some(0) || locks.min_mtp == Some(0) {
            return Err(Error::ZeroLock);
        }
        if keys.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(Error::KeyOrder);
        }
        for bytes in keys {
            key(bytes).map_err(|_| Error::InvalidKey)?;
        }
        Ok(Self {
            keys: keys.to_vec(),
            threshold,
            locks,
        })
    }

    pub fn policy(&self) -> Policy<'_> {
        Policy {
            keys: &self.keys,
            threshold: self.threshold,
            locks: self.locks,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER + self.keys.len() * 32);
        bytes.extend([VERSION, self.threshold as u8, self.keys.len() as u8]);
        bytes.extend(self.locks.min_height.unwrap_or(0).to_be_bytes());
        bytes.extend(self.locks.min_mtp.unwrap_or(0).to_be_bytes());
        for key in &self.keys {
            bytes.extend_from_slice(key);
        }
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER {
            return Err(Error::Length);
        }
        if bytes[0] != VERSION {
            return Err(Error::Version);
        }
        let threshold = usize::from(bytes[1]);
        let count = usize::from(bytes[2]);
        // До проверки ключей и выделения памяти ограничиваем весь вход.
        check_counts(count, threshold)?;
        if bytes.len() != HEADER + count * 32 {
            return Err(Error::Length);
        }
        let height = u64::from_be_bytes(bytes[3..11].try_into().unwrap());
        let mtp = u64::from_be_bytes(bytes[11..HEADER].try_into().unwrap());
        let locks = Locks {
            min_height: (height != 0).then_some(height),
            min_mtp: (mtp != 0).then_some(mtp),
        };
        let (keys, _) = bytes[HEADER..].as_chunks::<32>();
        Self::new(&Policy {
            keys,
            threshold,
            locks,
        })
    }
}
