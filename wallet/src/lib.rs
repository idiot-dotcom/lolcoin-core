#![forbid(unsafe_code)]
//! Public data only. Closed Devnet v2 single-key addresses.

use bech32::{primitives::decode::CheckedHrpstring, Bech32m, Hrp};
use lolcoin_core::policy::{Locks, Policy};
use lolcoin_core::policy_codec::Condition;

const PREFIX: &str = "loldev";

fn check(key: &[u8; 32]) -> Result<(), &'static str> {
    Condition::new(&Policy {
        keys: &[*key],
        threshold: 1,
        locks: Locks::default(),
    })
    .map(|_| ())
    .map_err(|_| "invalid Ed25519 public key")
}

pub fn encode(key: &[u8; 32]) -> Result<String, &'static str> {
    check(key)?;
    let hrp = Hrp::parse(PREFIX).map_err(|_| "invalid prefix")?;
    bech32::encode::<Bech32m>(hrp, key).map_err(|_| "encoding failed")
}

pub fn decode(text: &str) -> Result<[u8; 32], &'static str> {
    if text.len() > 90 {
        return Err("address too long");
    }
    let parsed = CheckedHrpstring::new::<Bech32m>(text).map_err(|_| "invalid Bech32m")?;
    let bytes: Vec<_> = parsed.byte_iter().collect();
    let key = bytes.try_into().map_err(|_| "expected a 32-byte key")?;
    // Re-encoding verifies the lab prefix, residual bits and canonical length.
    if !encode(&key)?.eq_ignore_ascii_case(text) {
        return Err("wrong prefix or noncanonical encoding");
    }
    Ok(key)
}
