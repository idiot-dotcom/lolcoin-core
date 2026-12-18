#![no_main]

use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use lolcoin_core::policy::{Locks, Policy, Proof, SpendContext};
use std::sync::OnceLock;

const MESSAGE: &[u8] = b"policy test";
type Vectors = [([u8; 32], [u8; 64]); 3];
static VECTORS: OnceLock<Vectors> = OnceLock::new();

fn vectors() -> Vectors {
    let mut rows = [1, 2, 3].map(|seed| {
        let key = SigningKey::from_bytes(&[seed; 32]);
        (key.verifying_key().to_bytes(), key.sign(MESSAGE).to_bytes())
    });
    rows.sort_by_key(|row| row.0);
    rows
}

fn height(input: u8) -> u64 {
    match input % 8 {
        0 => 0,
        1 => 99,
        2 => 100,
        3 => 101,
        4 => u64::MAX - 100,
        5 => u64::MAX - 99,
        6 => u64::MAX,
        _ => input.into(),
    }
}

fuzz_target!(|data: &[u8]| {
    let mut bytes = data.iter().copied().chain(std::iter::repeat(0));
    let mut next = || bytes.next().unwrap();
    let created_at = height(next());
    let spend_height = height(next());
    let previous_mtp = height(next());
    let min_height = height(next());
    let min_mtp = height(next());
    let flags = next();
    let context = SpendContext {
        created_at,
        spend_height,
        previous_mtp,
        coinbase: flags & 1 != 0,
    };
    let locks = Locks {
        min_height: (flags & 2 != 0).then_some(min_height),
        min_mtp: (flags & 4 != 0).then_some(min_mtp),
    };
    // Независимая модель складывает в u128 вместо вычитания высот.
    let maturity = u128::from(created_at) + if context.coinbase { 100 } else { 0 };
    let ready = u128::from(spend_height) >= maturity
        && (flags & 2 == 0 || spend_height >= min_height)
        && (flags & 4 == 0 || previous_mtp >= min_mtp);
    assert_eq!(locks.check(context).is_ok(), ready);

    let rows = VECTORS.get_or_init(vectors);
    let mut keys = rows.map(|row| row.0);
    let threshold = usize::from(next() % 5);
    let count = usize::from(next() % 5);
    let mut proofs = Vec::new();
    let mut mask = 0usize;
    let mut valid = threshold > 0 && threshold <= 3 && count == threshold;
    for _ in 0..count {
        let code = next();
        let index = usize::from(code & 3);
        let source = if code & 4 == 0 { index } else { index + 1 };
        let mut signature = rows[source % 3].1;
        if code & 8 != 0 {
            signature[63] |= 128;
        }
        // Каждая новая позиция должна быть старше всех уже занятых битов.
        valid &= index < 3 && (1 << index) > mask && code & 12 == 0;
        mask |= 1 << index;
        proofs.push(Proof { index, signature });
    }
    match flags & 24 {
        8 => keys.swap(0, 1),
        16 => keys[1] = keys[0],
        24 => keys[0] = [0; 32],
        _ => {}
    }
    let policy = Policy { keys: &keys, threshold, locks };
    let accepted = policy.verify(context, MESSAGE, &proofs).is_ok();
    assert_eq!(accepted, ready && valid && flags & 24 == 0);
});
