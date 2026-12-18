#![no_main]

use ed25519_dalek::SigningKey;
use libfuzzer_sys::fuzz_target;
use lolcoin_core::devnet::v2::Chain;
use lolcoin_core::policy::{Locks, Policy};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::wire_v2::Output;
use lolcoin_core::BLOCK_SUBSIDY;
use std::io::{self, Read};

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

// Model short reads and one interrupt at the final EOF probe.
struct Chunks<'a> {
    bytes: &'a [u8],
    width: usize,
    interrupted: bool,
}

impl Read for Chunks<'_> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if self.bytes.is_empty() && !self.interrupted {
            self.interrupted = true;
            return Err(io::ErrorKind::Interrupted.into());
        }
        let size = dst.len().min(self.width);
        self.bytes.read(&mut dst[..size])
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&tag, payload)) = data.split_first() else {
        return;
    };
    let mut chain = Chain::new().unwrap();
    let mut bytes = Vec::new();
    let reward = payout(BLOCK_SUBSIDY);
    for time in [60, 120] {
        let block = chain.mine_candidate(time, &reward, &[], 100_000).unwrap();
        chain.append_at(&block, time).unwrap();
        bytes.extend((block.len() as u32).to_be_bytes());
        bytes.extend(block);
    }

    let mut expected = chain.checkpoint();
    let mode = tag % 10;
    let n = payload
        .iter()
        .take(2)
        .fold(0usize, |n, b| n * 256 + *b as usize);
    let offset = n % bytes.len();
    match mode {
        0 | 1 => {}
        2 => bytes.truncate(offset),
        3 => bytes[offset] ^= 1 << (tag / 10 % 8),
        4 => bytes.push(tag),
        5 => expected.height -= 1,
        6 => expected.height += 1,
        7 => expected.network[n % 32] ^= 1,
        8 => expected.tip[n % 32] ^= 1,
        _ => bytes[..4].copy_from_slice(&u32::MAX.to_be_bytes()),
    }
    let reader = Chunks {
        bytes: &bytes,
        width: 1 + n % 128,
        interrupted: false,
    };
    let result = Chain::replay(reader, expected, 120);
    if mode < 2 {
        let recovered = result.unwrap();
        assert_eq!(recovered.checkpoint(), chain.checkpoint());
        let coins = recovered.snapshot().coins;
        assert_eq!(coins.len(), 2);
        for (point, original) in chain.snapshot().coins {
            let coin = &coins[point];
            assert_eq!(coin.height, original.height);
            assert!(coin.coinbase);
            assert_eq!(coin.output.amount, BLOCK_SUBSIDY);
            let condition = original.output.condition.encode();
            assert_eq!(coin.output.condition.encode(), condition);
        }
    } else {
        assert!(result.is_err());
    }
});
