//! Reversible changes for recent validated blocks. Rebuilt during verified open.
use super::branches::simulation::Outcome;
use super::branches::{block_work, Comparison};
use super::{Chain, Changes, Coin, Error, Hash, Header, OutPoint, Utxos};
use num_bigint::BigUint;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Retain at most one full Devnet fork window. Busy blocks can evict earlier.
const DEPTH: usize = 4096;
const POINTS: usize = 32_768;
const INPUT_BYTES: usize = 4_000_000;

pub(super) struct Delta {
    prior: BTreeMap<OutPoint, Option<Coin>>,
    work: BigUint,
    digest: Hash,
}

impl Delta {
    pub(super) fn apply(block: &[u8], target: Hash, changes: Changes, coins: &mut Utxos) -> Self {
        let mut prior = BTreeMap::new();
        changes.commit_tracking(coins, |point, old| {
            prior.insert(point, old);
        });
        Self {
            prior,
            work: block_work(target),
            digest: Sha256::digest(block).into(),
        }
    }

    // Swap the values instead of cloning a UTXO set. A second flip restores
    // this exact block, including the height and policy of every spent coin.
    fn flip(&mut self, coins: &mut Utxos) {
        for (point, prior) in &mut self.prior {
            *prior = match prior.take() {
                Some(coin) => coins.insert(*point, coin),
                None => coins.remove(point),
            };
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<Delta>,
    points: usize,
}

impl Cache {
    pub(super) fn push(&mut self, delta: Delta) {
        self.points += delta.prior.len();
        self.entries.push_back(delta);
        while self.entries.len() > DEPTH || self.points > POINTS {
            let evicted = self.entries.pop_front().expect("nonempty undo window");
            self.points -= evicted.prior.len();
        }
    }
}

pub struct Effects<'a> {
    pub points: BTreeSet<OutPoint>,
    detached: &'a [(Header, Delta)],
}

impl Effects<'_> {
    /// Offset zero is the former tip. Authenticate the whole stored body
    /// before re-admitting any of its transfers to the queue.
    pub fn matches_detached(&self, offset: usize, block: &[u8]) -> bool {
        self.detached
            .get(offset)
            .is_some_and(|(_, d)| Hash::from(Sha256::digest(block)) == d.digest)
    }
}

struct Trial<'a> {
    chain: &'a mut Chain,
    detached: Vec<(Header, Delta)>,
    attached: Vec<Delta>,
}

impl Drop for Trial<'_> {
    fn drop(&mut self) {
        // Covers invalid candidates, ties, losing branches and failed writes.
        for mut delta in self.attached.drain(..).rev() {
            self.chain.history.headers.pop();
            delta.flip(&mut self.chain.coins);
        }
        for (header, mut delta) in self.detached.drain(..).rev() {
            delta.flip(&mut self.chain.coins);
            self.chain.history.headers.push(header);
            self.chain.recent.push(delta);
        }
    }
}

impl Chain {
    pub fn undo_depth(&self) -> usize {
        self.recent.entries.len()
    }

    /// None requires the caller to use full replay. No candidate is trusted
    /// on the basis of a header preview or work reported by a peer.
    pub fn try_recent<E: From<Error>>(
        &mut self,
        base: u64,
        blocks: &[Vec<u8>],
        now: u64,
        persist: impl FnOnce(&Chain, &Comparison, Effects<'_>) -> Result<(), E>,
    ) -> Result<Option<Outcome>, E> {
        let height = self.history.height();
        if base > height || height - base > self.undo_depth() as u64 || blocks.len() > DEPTH {
            return Ok(None);
        }
        let mut budget = INPUT_BYTES;
        for block in blocks {
            let Some(left) = budget.checked_sub(block.len()) else {
                return Ok(None);
            };
            budget = left;
        }
        let mut trial = Trial {
            chain: self,
            detached: Vec::new(),
            attached: Vec::new(),
        };
        let mut active = BigUint::default();
        for _ in base..height {
            let chain = &mut trial.chain;
            let mut delta = chain.recent.entries.pop_back().expect("covered by window");
            chain.recent.points -= delta.prior.len();
            active += &delta.work;
            let header = chain.history.headers.pop().expect("above genesis");
            delta.flip(&mut chain.coins);
            trial.detached.push((header, delta));
        }

        let mut candidate = BigUint::default();
        let mut remaining = POINTS;
        let mut common_height = base;
        for block in blocks {
            let chain = &mut trial.chain;
            let (header, changes) = chain.prepare_block(block, now)?;
            // Bound the temporary undo log separately from the detached one.
            // Intra-block spends may overestimate it. Drop restores the active
            // chain before the storage layer retries through verified replay.
            let cost = changes.created.len() + changes.spent.len();
            let Some(left) = remaining.checked_sub(cost) else {
                return Ok(None);
            };
            remaining = left;
            let target = chain.history.target().map_err(Error::Header)?;
            if chain.history.height() == common_height && common_height < height {
                let index = (height - common_height - 1) as usize;
                if trial.detached[index].0 == header {
                    common_height += 1;
                }
            }
            let delta = Delta::apply(block, target, changes, &mut chain.coins);
            candidate += &delta.work;
            trial.attached.push(delta);
            chain.history.headers.push(header);
        }
        let work_order = active.cmp(&candidate);
        match work_order {
            Ordering::Greater => return Ok(Some(Outcome::Lighter)),
            Ordering::Equal => return Ok(Some(Outcome::Equal)),
            Ordering::Less => {}
        }
        let fork = Comparison {
            common_height,
            left_blocks: height - common_height,
            right_blocks: trial.chain.history.height() - common_height,
            work_order,
        };
        let detached = &trial.detached[..fork.left_blocks as usize];
        let added = &trial.attached[(common_height - base) as usize..];
        let points = detached
            .iter()
            .map(|(_, d)| d)
            .chain(added)
            .flat_map(|d| d.prior.keys().copied())
            .collect();
        persist(trial.chain, &fork, Effects { points, detached })?;
        trial.detached.clear();
        for delta in trial.attached.drain(..) {
            trial.chain.recent.push(delta);
        }
        Ok(Some(Outcome::Switched(fork)))
    }
}
