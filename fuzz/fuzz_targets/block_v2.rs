#![no_main]

use ed25519_dalek::SigningKey;
use libfuzzer_sys::fuzz_target;
use lolcoin_core::devnet::v2::Chain;
use lolcoin_core::policy::{Locks, Policy};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::wire::HEADER_SIZE;
use lolcoin_core::wire_v2::Output;
use lolcoin_core::BLOCK_SUBSIDY;

fn payout(amount: u64) -> Output {
    let key = SigningKey::from_bytes(&[4; 32]).verifying_key().to_bytes();
    let condition = Condition::new(&Policy {
        keys: &[key],
        threshold: 1,
        locks: Locks::default(),
    })
    .unwrap();
    Output { amount, condition }
}

fuzz_target!(|data: &[u8]| {
    let Some((&selector, bytes)) = data.split_first() else {
        return;
    };
    let mode = selector % 8;
    let n = bytes.first().copied().unwrap_or(0) as usize;
    let amount = match mode {
        1 => BLOCK_SUBSIDY + 1 + n as u64,
        2 => 0,
        _ => BLOCK_SUBSIDY - n as u64,
    };
    let mut chain = Chain::new().unwrap();
    let first = chain
        .mine_candidate(60, &payout(BLOCK_SUBSIDY), &[], 100_000)
        .unwrap();
    chain.append_at(&first, 60).unwrap();
    let tip = chain.tip().clone();
    let original = *chain.snapshot().coins.keys().next().unwrap();

    // Mine before mutating so malformed bodies reach checks beyond proof of work.
    // A second transaction cannot spend anything at height two.
    let extra = [bytes];
    let batch: &[&[u8]] = if mode == 6 && bytes.len() >= 21 {
        &extra
    } else {
        &[]
    };
    let mut block = chain
        .mine_candidate(120, &payout(amount), batch, 100_000)
        .unwrap();
    let offset = HEADER_SIZE + n % (block.len() - HEADER_SIZE);
    match mode {
        3 => block.truncate(n % block.len()),
        4 => block[HEADER_SIZE..HEADER_SIZE + 4].copy_from_slice(&u32::MAX.to_be_bytes()),
        5 => block[offset] ^= 1 << (selector / 8 % 8),
        6 if batch.is_empty() => block.push(0),
        7 => block = first,
        _ => {}
    }

    let result = chain.append_at(&block, 120);
    let view = chain.snapshot();
    assert_eq!(view.coins[&original].output.amount, BLOCK_SUBSIDY);
    if mode == 0 {
        assert_eq!(result, Ok(0));
        assert_eq!(view.height, 3);
        assert_eq!(view.coins.len(), 2);
        let total: u64 = view.coins.values().map(|c| c.output.amount).sum();
        assert_eq!(total, BLOCK_SUBSIDY + amount);
    } else {
        assert!(result.is_err());
        assert_eq!(chain.tip(), &tip);
        assert_eq!(view.coins.len(), 1);
        assert_eq!(view.height, 2);
    }
});
