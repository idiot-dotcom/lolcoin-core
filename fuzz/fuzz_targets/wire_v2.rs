#![no_main]

use ed25519_dalek::SigningKey;
use libfuzzer_sys::fuzz_target;
use lolcoin_core::wire_v2::Transaction;
use std::sync::OnceLock;

static OWNER: OnceLock<[u8; 32]> = OnceLock::new();

fn check(bytes: &[u8]) {
    if let Ok(tx) = Transaction::decode(bytes) {
        assert_eq!(tx.encode().unwrap(), bytes);
    }
}

fuzz_target!(|data: &[u8]| {
    check(data);
    let Some((&mode, edits)) = data.split_first() else { return };
    let owner = OWNER.get_or_init(|| {
        let key = SigningKey::from_bytes(&[1; 32]);
        key.verifying_key().to_bytes()
    });
    // Строим независимый образец с 1–4 входами и 1–16 подписями на вход.
    let inputs = u32::from(mode % 4) + 1;
    let proofs = (mode / 4) % 16 + 1;
    let mut bytes = vec![0, 0, 0, 2, 0];
    bytes.extend(inputs.to_be_bytes());
    for index in 0..inputs {
        bytes.extend([9; 32]);
        bytes.extend(index.to_be_bytes());
    }
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(49u64.to_be_bytes());
    bytes.extend(51u32.to_be_bytes());
    bytes.extend([1, 1, 1]);
    bytes.extend([0; 16]);
    bytes.extend_from_slice(owner);
    for _ in 0..inputs {
        bytes.push(proofs);
        for index in 0..proofs {
            bytes.push(index);
            bytes.extend([index; 64]);
        }
    }
    let tx = Transaction::decode(&bytes).unwrap();
    assert_eq!(tx.inputs.len(), inputs as usize);
    assert_eq!(tx.encode().unwrap(), bytes);
    for edit in edits.chunks_exact(3).take(16) {
        let offset = usize::from(u16::from_be_bytes([edit[0], edit[1]])) % bytes.len();
        bytes[offset] ^= edit[2];
    }
    check(&bytes);
    check(&bytes[..bytes.len() - 1]);
});
