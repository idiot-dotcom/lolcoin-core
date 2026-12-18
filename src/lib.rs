#![forbid(unsafe_code)]
//! Experimental LOLCOIN core. Not a production blockchain.

pub mod authorization;
pub mod block;
pub mod chain;
pub mod consensus;
pub mod devnet;
pub mod difficulty;
pub mod genesis;
pub mod mempool;
pub mod mining;
pub mod policy;
pub mod policy_codec;
pub mod policy_signing;
pub mod signature;
pub mod transaction;
pub mod transfer;
pub mod utxo;
pub mod utxo_v2;
pub mod wire;
pub mod wire_v2;

/// Количество минимальных единиц в одном LOL.
pub const ATOMIC_UNITS_PER_LOL: u64 = 100_000_000;
/// Награда за обычный блок без комиссий, в минимальных единицах.
pub const BLOCK_SUBSIDY: u64 = 50 * ATOMIC_UNITS_PER_LOL;
/// Целевой интервал между блоками в секундах.
pub const TARGET_BLOCK_SECONDS: u64 = 60;
/// Минимальная глубина созревания награды в блоках.
pub const COINBASE_MATURITY: u64 = 100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsidy_in_atomic_units() {
        assert_eq!(BLOCK_SUBSIDY, 5_000_000_000);
    }
}
