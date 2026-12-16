//! Заголовок экспериментального блока / Experimental block header.
//! Формат предназначен только для локального прототипа.

use sha2::{Digest, Sha256};

/// Размер SHA-256 хеша в байтах.
pub const HASH_SIZE: usize = 32;

/// Заголовок: метаданные, которые участвуют в вычислении хеша блока.
/// Experimental header; transaction commitment is not implemented yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockHeader {
    pub version: u32,
    pub previous_hash: [u8; HASH_SIZE],
    /// Время в секундах Unix, а не миллисекундах.
    pub timestamp: u64,
    /// Число, которое майнер меняет при поиске подходящего хеша.
    pub nonce: u64,
}

impl BlockHeader {
    /// Кодирует поля в фиксированном порядке (big-endian).
    /// Encode the prototype header deterministically.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.version.to_be_bytes());
        bytes.extend_from_slice(&self.previous_hash);
        bytes.extend_from_slice(&self.timestamp.to_be_bytes());
        bytes.extend_from_slice(&self.nonce.to_be_bytes());
        bytes
    }

    /// Вычисляет SHA-256 от байтов заголовка.
    /// Hash the encoded prototype header.
    pub fn hash(&self) -> [u8; HASH_SIZE] {
        Sha256::digest(self.encode()).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_header() -> BlockHeader {
        BlockHeader {
            version: 1,
            previous_hash: [0; HASH_SIZE],
            timestamp: 0,
            nonce: 0,
        }
    }

    #[test]
    fn encoding_has_expected_field_order() {
        let header = BlockHeader {
            version: 1,
            previous_hash: [2; HASH_SIZE],
            timestamp: 3,
            nonce: 4,
        };
        let bytes = header.encode();

        // Проверяем размер и расположение каждого поля.
        assert_eq!(bytes.len(), 52);
        assert_eq!(&bytes[0..4], &1u32.to_be_bytes());
        assert_eq!(&bytes[4..36], &[2; HASH_SIZE]);
        assert_eq!(&bytes[36..44], &3u64.to_be_bytes());
        assert_eq!(&bytes[44..52], &4u64.to_be_bytes());
    }

    #[test]
    fn identical_headers_have_identical_hashes() {
        assert_eq!(sample_header().hash(), sample_header().hash());
    }

    #[test]
    fn changing_nonce_changes_hash() {
        let original = sample_header();
        let mut modified = original.clone();
        modified.nonce = 1;
        assert_ne!(original.hash(), modified.hash());
    }

    #[test]
    fn changing_parent_changes_hash() {
        let original = sample_header();
        let mut modified = original.clone();
        modified.previous_hash[0] = 1;
        assert_ne!(original.hash(), modified.hash());
    }
}
