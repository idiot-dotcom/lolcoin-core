#![forbid(unsafe_code)]
//! Experimental LOLCOIN core. Not a production blockchain.

/// Atomic units in one LOL.
pub const ATOMIC_UNITS_PER_LOL: u64 = 100_000_000;
/// Ordinary block subsidy, excluding transaction fees.
pub const BLOCK_SUBSIDY: u64 = 50 * ATOMIC_UNITS_PER_LOL;
pub const TARGET_BLOCK_SECONDS: u64 = 60;
pub const COINBASE_MATURITY: u64 = 100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsidy_in_atomic_units() {
        assert_eq!(BLOCK_SUBSIDY, 5_000_000_000);
    }
}
