#![no_main]

use ed25519_dalek::SigningKey;
use libfuzzer_sys::fuzz_target;
use lolcoin_core::devnet::v2::branches::simulation::{Outcome, Simulation};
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

fn history(count: u8, amount: u64) -> (Chain, Vec<Vec<u8>>) {
    let mut chain = Chain::new().unwrap();
    let mut blocks = Vec::new();
    let reward = payout(amount);
    for height in 1..=count {
        let time = u64::from(height) * 60;
        let block = chain.mine_candidate(time, &reward, &[], 100_000).unwrap();
        chain.append_at(&block, time).unwrap();
        blocks.push(block);
    }
    (chain, blocks)
}

fuzz_target!(|data: &[u8]| {
    let &[a, b, offset] = data else {
        return;
    };
    let (old, left) = history(a % 5, BLOCK_SUBSIDY);
    let (new, mut right) = history(b % 5, BLOCK_SUBSIDY - 1);
    let mut sim = Simulation::new(left.iter().map(Vec::as_slice), 240, 0).unwrap();
    if let Some(last) = right.last_mut() {
        let index = HEADER_SIZE + usize::from(offset) % (last.len() - HEADER_SIZE);
        last[index] ^= 1;
        let bad = sim.consider(right.iter().map(Vec::as_slice), 240);
        assert!(bad.is_err());
        assert_eq!(sim.active().chain().checkpoint(), old.checkpoint());
        right.last_mut().unwrap()[index] ^= 1;
    }
    let result = sim.consider(right.iter().map(Vec::as_slice), 240).unwrap();
    // With scheduled timestamps each block adds the same work.
    let expected = match result {
        Outcome::Switched(fork) => {
            assert!(right.len() > left.len());
            assert_eq!(fork.common_height, 0);
            new
        }
        Outcome::Equal => {
            assert_eq!(right.len(), left.len());
            old
        }
        Outcome::Lighter => {
            assert!(right.len() < left.len());
            old
        }
    };
    assert_eq!(sim.active().chain().checkpoint(), expected.checkpoint());
    assert!(sim.pending().is_empty());
});
