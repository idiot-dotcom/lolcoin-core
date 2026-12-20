#![no_main]

use ed25519_dalek::SigningKey;
use libfuzzer_sys::fuzz_target;
use lolcoin_core::policy_codec::Condition;
use std::sync::OnceLock;

static KEYS: OnceLock<[[u8; 32]; 16]> = OnceLock::new();

fn check(bytes: &[u8]) {
    if let Ok(condition) = Condition::decode(bytes) {
        assert_eq!(condition.encode(), bytes);
    }
}

fuzz_target!(|data: &[u8]| {
    check(data);
    if data.len() < 2 {
        return;
    }
    // Строим корректный образец независимо от кодировщика и затем искажаем его.
    let keys = KEYS.get_or_init(|| {
        let mut keys = std::array::from_fn(|i| {
            let key = SigningKey::from_bytes(&[i as u8 + 1; 32]);
            key.verifying_key().to_bytes()
        });
        keys.sort();
        keys
    });
    let n = data[0] % 16 + 1;
    let m = data[1] % n + 1;
    let mut bytes = vec![1, m, n];
    let mut limits = [0; 16];
    for (dst, src) in limits.iter_mut().zip(&data[2..]) {
        *dst = *src;
    }
    bytes.extend(limits);
    for key in &keys[..usize::from(n)] {
        bytes.extend_from_slice(key);
    }
    let condition = Condition::decode(&bytes).unwrap();
    assert_eq!(condition.policy().threshold, usize::from(m));
    assert_eq!(condition.policy().keys, &keys[..usize::from(n)]);
    assert_eq!(condition.encode(), bytes);
    for edit in data[2..].chunks_exact(3).take(8) {
        let offset = usize::from(u16::from_be_bytes([edit[0], edit[1]])) % bytes.len();
        bytes[offset] ^= edit[2];
    }
    check(&bytes);
});
