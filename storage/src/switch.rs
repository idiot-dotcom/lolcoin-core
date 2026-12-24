//! Revalidate a bounded local candidate. Only the differing suffix and coins
//! belong in the durable batch. Recovery still verifies the complete history.

use super::{coin_key, coin_value, journal, key, tip, write, Error, JournaledStore, WriteBatch};
use lolcoin_core::devnet::v2::branches::simulation::Outcome;
use lolcoin_core::devnet::v2::branches::{Branch, Comparison};
use lolcoin_core::devnet::v2::replay::Checkpoint;
use lolcoin_core::devnet::v2::undo::Effects;
use lolcoin_core::devnet::v2::{block_hash, transfers, Chain};
use lolcoin_core::mempool::v2::Mempool;
use lolcoin_core::utxo_v2::Utxos;
use rocksdb::DB;
use std::cmp::Ordering;

struct Publication<'a> {
    db: &'a DB,
    journal: &'a DB,
    stopped: &'a mut bool,
    pending: &'a mut Vec<Vec<u8>>,
    limit: usize,
    before: Checkpoint,
    base: u64,
    blocks: &'a [Vec<u8>],
}

enum Updates<'a> {
    Recent(Effects<'a>),
    Replay(&'a Utxos),
}

fn read_block(db: &DB, height: u64) -> Result<Vec<u8>, Error> {
    let index = key(b'i', &height.to_be_bytes());
    let hash = db.get(index)?.ok_or(Error::Inconsistent)?;
    db.get(key(b'b', &hash))?.ok_or(Error::Inconsistent)
}

impl JournaledStore {
    /// Fetch one accepted block. Genesis is implicit and has no disk record.
    pub fn block(&self, height: u64) -> Result<Vec<u8>, Error> {
        if self.store.stopped {
            return Err(Error::ReopenRequired);
        }
        read_block(&self.store.db, height)
    }

    pub fn consider(&mut self, blocks: &[Vec<u8>], now: u64) -> Result<Outcome, Error> {
        self.consider_with_pool(blocks, now, &mut Vec::new(), 0)
    }

    /// Publish the volatile queue only after durable confirmation. Reopen on I/O error.
    pub fn consider_with_pool(
        &mut self,
        blocks: &[Vec<u8>],
        now: u64,
        pending: &mut Vec<Vec<u8>>,
        limit: usize,
    ) -> Result<Outcome, Error> {
        self.consider_suffix(0, blocks, now, pending, limit)
    }

    /// Rewind recent changes in memory. Older forks use verified replay.
    pub fn consider_suffix(
        &mut self,
        base: u64,
        blocks: &[Vec<u8>],
        now: u64,
        pending: &mut Vec<Vec<u8>>,
        limit: usize,
    ) -> Result<Outcome, Error> {
        if self.store.stopped {
            return Err(Error::ReopenRequired);
        }
        let before = self.chain().checkpoint();
        let db = &self.store.db;
        if base > before.height {
            return Err(Error::Inconsistent);
        }
        super::require(db, b"network", &before.network)?;
        super::require(db, b"tip", &tip(before.height, &before.tip))?;
        let chain = &mut self.store.chain;
        if base > 0 {
            let anchor = chain.hash_at(base).ok_or(Error::Inconsistent)?;
            super::require(db, &key(b'i', &base.to_be_bytes()), &anchor)?;
        }
        let mut publication = Publication {
            db,
            journal: &self.journal,
            stopped: &mut self.store.stopped,
            pending,
            limit,
            before,
            base,
            blocks,
        };
        let outcome = chain.try_recent(base, blocks, now, |new, fork, effects| {
            publication.commit(new, fork, Updates::Recent(effects))
        })?;
        if let Some(result) = outcome {
            return Ok(result);
        }

        let mut candidate = Branch::start(chain.origin())?;
        let mut active = Branch::start(chain.origin())?;
        for height in 1..=before.height {
            let block = read_block(db, height)?;
            active.append_at(&block, now)?;
            if height <= base {
                candidate.append_at(&block, now)?;
            }
            let index = key(b'i', &height.to_be_bytes());
            super::require(db, &index, &active.chain().tip().hash())?;
        }
        if active.chain().checkpoint() != before {
            return Err(Error::Inconsistent);
        }

        for block in blocks {
            candidate.append_at(block, now)?;
        }
        let fork = active.compare(&candidate);
        match fork.work_order {
            Ordering::Greater => return Ok(Outcome::Lighter),
            Ordering::Equal => return Ok(Outcome::Equal),
            Ordering::Less => {}
        }
        let old = Updates::Replay(chain.snapshot().coins);
        publication.commit(candidate.chain(), &fork, old)?;
        *chain = candidate.into_chain();
        Ok(Outcome::Switched(fork))
    }
}

impl Publication<'_> {
    fn commit(
        &mut self,
        chain: &Chain,
        fork: &Comparison,
        updates: Updates<'_>,
    ) -> Result<(), Error> {
        let db = self.db;
        let after = chain.checkpoint();
        let mut batch = WriteBatch::default();
        let mut pool = Mempool::new(chain.snapshot(), self.limit);
        for height in fork.common_height + 1..=self.before.height {
            let index = key(b'i', &height.to_be_bytes());
            let hash = db.get(&index)?.ok_or(Error::Inconsistent)?;
            let block = db.get(key(b'b', &hash))?.ok_or(Error::Inconsistent)?;
            if let Updates::Recent(effects) = &updates {
                let offset = (self.before.height - height) as usize;
                let actual = block_hash(&block).ok_or(Error::Inconsistent)?;
                if !effects.matches_detached(offset, &block) || actual.as_slice() != hash {
                    return Err(Error::Inconsistent);
                }
            }
            // Detached parents must be available before pending children.
            if self.limit > 0 {
                for tx in transfers(&block)? {
                    let _ = pool.admit(tx);
                }
            }
            if height > after.height {
                batch.delete(index);
            }
            batch.delete(key(b'b', &hash));
            batch.delete(key(b'h', &hash));
        }
        for tx in self.pending.iter() {
            let _ = pool.admit(tx);
        }
        let next = pool.into_ordered();
        let start = (fork.common_height - self.base) as usize;
        for (i, block) in self.blocks.iter().enumerate().skip(start) {
            let height = self.base + i as u64 + 1;
            let hash = chain.hash_at(height).ok_or(Error::Inconsistent)?;
            let header = chain.header_bytes(height).ok_or(Error::Inconsistent)?;
            batch.put(key(b'b', &hash), block);
            batch.put(key(b'h', &hash), header);
            batch.put(key(b'i', &height.to_be_bytes()), hash);
        }
        let new = chain.snapshot().coins;
        match updates {
            Updates::Recent(effects) => {
                for point in effects.points {
                    if let Some(coin) = new.get(&point) {
                        batch.put(coin_key(&point), coin_value(coin));
                    } else {
                        batch.delete(coin_key(&point));
                    }
                }
            }
            Updates::Replay(old) => {
                for point in old.keys() {
                    if !new.contains_key(point) {
                        batch.delete(coin_key(point));
                    }
                }
                for (point, coin) in new {
                    let bytes = coin_value(coin);
                    if old.get(point).is_none_or(|prev| coin_value(prev) != bytes) {
                        batch.put(coin_key(point), bytes);
                    }
                }
            }
        }
        batch.put(b"tip", tip(after.height, &after.tip));

        // On uncertain writes the trial rolls back in memory and we require reopen.
        *self.stopped = true;
        journal::switching(self.journal, self.before, after)?;
        write(db, batch)?;
        journal::save(self.journal, after, None)?;
        *self.pending = next;
        *self.stopped = false;
        Ok(())
    }
}
