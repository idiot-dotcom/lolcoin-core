#![no_main]

use libfuzzer_sys::fuzz_target;
use lolcoin_core::block::BlockHeader;
use lolcoin_core::chain::{Chain, MAX_FUTURE_SECONDS};
use lolcoin_core::consensus::ConsensusError;
use lolcoin_core::genesis::DEVNET_POW_LIMIT;

fuzz_target!(|input: (u8, u64, u64, u64)| {
    let (mode, timestamp, nonce, now) = input;
    let mut chain = Chain::new().unwrap();
    let parent = chain.tip().clone();
    let mut header = BlockHeader {
        version: 1,
        previous_hash: parent.hash(),
        timestamp,
        nonce,
    };

    // Независимо проверяем порядок отказов для первого блока.
    match mode % 3 {
        1 => header.version = 2,
        2 => header.previous_hash[0] ^= 1,
        _ => {}
    }
    let expected = if header.version != 1 {
        Err(ConsensusError::UnsupportedVersion)
    } else if header.previous_hash != parent.hash() {
        Err(ConsensusError::WrongParent)
    } else if header.hash() > DEVNET_POW_LIMIT {
        Err(ConsensusError::InsufficientWork)
    } else if timestamp == 0 {
        Err(ConsensusError::TimestampTooOld)
    } else if timestamp > now.saturating_add(MAX_FUTURE_SECONDS) {
        Err(ConsensusError::TimestampTooFarInFuture)
    } else {
        Ok(())
    };
    assert_eq!(chain.append_at(header.clone(), now), expected);
    if expected.is_ok() {
        assert_eq!(chain.height(), 1);
        assert_eq!(chain.tip(), &header);
    } else {
        assert_eq!(chain.height(), 0);
        assert_eq!(chain.tip(), &parent);
    }
    chain.validate().unwrap();
});
