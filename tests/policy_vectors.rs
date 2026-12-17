//! Независимая сверка в Linux CI. Требуется OpenSSL 3.
#![cfg(target_os = "linux")]

use lolcoin_core::policy::{Locks, Policy, Proof, SpendContext};
use std::io::Write;
use std::process::{Command, Stdio};

const MESSAGE: &[u8] = include_bytes!("policy_message.txt");

fn openssl(seed: u8, args: &[&str]) -> Vec<u8> {
    // Тестовый PKCS#8 Ed25519. Секреты пользователя не используются.
    let prefix = [48, 46, 2, 1, 0, 48, 5, 6, 3, 43, 101, 112, 4, 34, 4, 32];
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("OpenSSL 3");
    let mut input = child.stdin.take().unwrap();
    input.write_all(&prefix).unwrap();
    input.write_all(&[seed; 32]).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    output.stdout
}

fn vector(seed: u8) -> ([u8; 32], [u8; 64]) {
    let export = ["pkey", "-inform", "DER", "-pubout", "-outform", "DER"];
    let public = openssl(seed, &export);
    assert_eq!(public.len(), 44);
    let args = [
        "pkeyutl",
        "-sign",
        "-rawin",
        "-inkey",
        "/dev/stdin",
        "-keyform",
        "DER",
        "-in",
        "tests/policy_message.txt",
    ];
    let key = public[12..].try_into().unwrap();
    let signature = openssl(seed, &args).try_into().unwrap();
    (key, signature)
}

#[test]
fn openssl_signatures_match_all_three_key_quorums() {
    let mut vectors = [11, 22, 33].map(vector);
    vectors.sort_by_key(|pair| pair.0);
    let keys = vectors.map(|pair| pair.0);
    let context = SpendContext {
        created_at: 1,
        spend_height: 101,
        coinbase: true,
        previous_mtp: 6000,
    };
    // Битовые маски допустимых подмножеств для каждого порога.
    let allowed: [&[usize]; 3] = [&[1, 2, 4], &[3, 5, 6], &[7]];
    for (index, masks) in allowed.iter().enumerate() {
        let policy = Policy {
            keys: &keys,
            threshold: index + 1,
            locks: Locks::default(),
        };
        for mask in 0..8 {
            let mut proofs = Vec::new();
            for (index, &(_, signature)) in vectors.iter().enumerate() {
                if mask & (1 << index) != 0 {
                    proofs.push(Proof { index, signature });
                }
            }
            let accepted = policy.verify(context, MESSAGE, &proofs).is_ok();
            assert_eq!(accepted, masks.contains(&mask));
            assert!(policy.verify(context, b"changed", &proofs).is_err());
        }
    }
}
