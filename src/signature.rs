//! Проверка подписей через библиотеку Ed25519, без собственной криптографии.

use ed25519_dalek::{Signature, VerifyingKey};

/// Проверяет подпись сообщения. Формат сообщения задаётся вызывающим кодом.
/// Не является проверкой права расходования UTXO.
pub fn verify_signature(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    key.verify_strict(message, &Signature::from_bytes(signature))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 8032, раздел 7.1, TEST 1: пустое сообщение.
    fn decode<const N: usize>(hex: &str) -> [u8; N] {
        assert_eq!(hex.len(), N * 2);
        std::array::from_fn(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
    }

    fn vector() -> ([u8; 32], [u8; 64]) {
        (
            decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"),
            decode(concat!(
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
                "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
            )),
        )
    }

    #[test]
    fn accepts_rfc8032_vector() {
        let (key, signature) = vector();
        assert!(verify_signature(&key, b"", &signature));
    }

    #[test]
    fn rejects_changed_message() {
        let (key, signature) = vector();
        assert!(!verify_signature(&key, b"changed", &signature));
    }

    #[test]
    fn rejects_changed_signature() {
        let (key, mut signature) = vector();
        signature[0] ^= 1;
        assert!(!verify_signature(&key, b"", &signature));
    }

    #[test]
    fn rejects_wrong_key() {
        let (_, signature) = vector();
        assert!(!verify_signature(&[0; 32], b"", &signature));
    }
}
