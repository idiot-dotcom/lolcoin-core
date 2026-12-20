//! Local full-replay experiment. No disk writes or network activation.
//! Caller supplies a finite history starting at height one, excluding genesis.

use super::super::{transactions, Error, HEADER_SIZE};
use super::{Branch, Comparison};
use crate::mempool::v2::{Error as PoolError, Mempool};
use std::cmp::Ordering;

struct History {
    branch: Branch,
    // Each slot holds the signed non-coinbase transfers of one accepted block.
    transfers: Vec<Vec<Vec<u8>>>,
}

impl History {
    fn replay<'a>(blocks: impl IntoIterator<Item = &'a [u8]>, now: u64) -> Result<Self, Error> {
        let mut branch = Branch::new()?;
        let mut transfers = Vec::new();
        for block in blocks {
            branch.append_at(block, now)?;
            let records = transactions(&block[HEADER_SIZE..])?;
            transfers.push(records.into_iter().skip(1).map(<[u8]>::to_vec).collect());
        }
        Ok(Self { branch, transfers })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Lighter,
    Equal,
    Switched(Comparison),
}

pub struct Simulation {
    active: History,
    pending: Vec<Vec<u8>>,
    limit: usize,
}

impl Simulation {
    pub fn new<'a>(
        blocks: impl IntoIterator<Item = &'a [u8]>,
        now: u64,
        limit: usize,
    ) -> Result<Self, Error> {
        Ok(Self {
            active: History::replay(blocks, now)?,
            pending: Vec::new(),
            limit,
        })
    }

    pub fn active(&self) -> &Branch {
        &self.active.branch
    }

    pub fn pending(&self) -> &[Vec<u8>] {
        &self.pending
    }

    /// Import a pending batch through normal admission, atomically on error.
    pub fn enqueue(&mut self, batch: &[&[u8]]) -> Result<(), PoolError> {
        let mut pool = Mempool::new(self.active().chain().snapshot(), self.limit);
        for tx in &self.pending {
            pool.admit(tx)?;
        }
        for tx in batch {
            pool.admit(tx)?;
        }
        self.pending = pool.into_ordered();
        Ok(())
    }

    /// Compare active (left) with candidate (right). Never resolve equal work.
    pub fn consider<'a>(
        &mut self,
        blocks: impl IntoIterator<Item = &'a [u8]>,
        now: u64,
    ) -> Result<Outcome, Error> {
        let candidate = History::replay(blocks, now)?;
        let fork = self.active().compare(&candidate.branch);
        match fork.work_order {
            Ordering::Greater => return Ok(Outcome::Lighter),
            Ordering::Equal => return Ok(Outcome::Equal),
            Ordering::Less => {}
        }

        // A pending child may depend on a parent in a disconnected block.
        // Recheck parents first, then the previous queue in admission order.
        let detached = &self.active.transfers[fork.common_height as usize..];
        let mut pool = Mempool::new(candidate.branch.chain().snapshot(), self.limit);
        for tx in detached.iter().flatten().chain(&self.pending) {
            // Invalidated spends and policy rejections must not veto a valid fork.
            let _ = pool.admit(tx);
        }
        let pending = pool.into_ordered();
        *self = Self {
            active: candidate,
            pending,
            limit: self.limit,
        };
        Ok(Outcome::Switched(fork))
    }
}
