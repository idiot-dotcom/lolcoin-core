//! Read-only fork comparison for the v2 experiment, not an activation rule.
//! Each branch owns an independent validated history and coin set.

pub mod simulation;

use super::{Chain, Error};
use num_bigint::BigUint;
use std::cmp::Ordering;

pub struct Branch {
    chain: Chain,
    work: BigUint,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Comparison {
    pub common_height: u64,
    pub left_blocks: u64,
    pub right_blocks: u64,
    /// Left work compared to right work. Equal never selects a winner.
    pub work_order: Ordering,
}

// The target is inclusive. Only accept targets derived by the validated chain.
pub(super) fn block_work(target: [u8; 32]) -> BigUint {
    let range = BigUint::from(1u8) << 256usize;
    range / (BigUint::from_bytes_be(&target) + 1u8)
}

impl Branch {
    pub fn new() -> Result<Self, Error> {
        Self::start(super::Origin::Lab)
    }

    pub fn start(origin: super::Origin) -> Result<Self, Error> {
        Ok(Self {
            chain: Chain::start(origin)?,
            work: BigUint::default(),
        })
    }

    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    pub fn into_chain(self) -> Chain {
        self.chain
    }

    pub fn work(&self) -> &BigUint {
        &self.work
    }

    /// Use the parent context, then credit work only after full block admission.
    pub fn append_at(&mut self, block: &[u8], now: u64) -> Result<u128, Error> {
        let target = self.chain.history.target().map_err(Error::Header)?;
        let fees = self.chain.append_at(block, now)?;
        self.work += block_work(target);
        Ok(fees)
    }

    pub fn compare(&self, other: &Self) -> Comparison {
        let left = &self.chain.history;
        let right = &other.chain.history;
        // A matching validated header commits to its ancestors. Only compare
        // branches of the same network, never a peer's claimed fork height.
        assert_eq!(left.network_id(), right.network_id());
        let mut common_height = 0;
        let mut upper = left.height().min(right.height());
        while common_height < upper {
            let mid = common_height + (upper - common_height).div_ceil(2);
            if left.headers[mid as usize] == right.headers[mid as usize] {
                common_height = mid;
            } else {
                upper = mid - 1;
            }
        }
        Comparison {
            common_height,
            left_blocks: left.height() - common_height,
            right_blocks: right.height() - common_height,
            work_order: self.work.cmp(&other.work),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inclusive_target_and_wide_totals() {
        assert_eq!(block_work([255; 32]), BigUint::from(1u8));
        let mut target = [255; 32];
        target[0] = 0;
        assert_eq!(block_work(target), BigUint::from(256u32));
        let mut one = [0; 32];
        one[31] = 1;
        let work = block_work(one);
        assert_eq!(&work + &work, BigUint::from(1u8) << 256usize);
        one[31] = 2;
        let third = block_work(one);
        let range = BigUint::from(1u8) << 256usize;
        assert_eq!(third * 3u8 + 1u8, range);
    }
}
