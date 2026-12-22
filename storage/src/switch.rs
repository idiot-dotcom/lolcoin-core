//! Revalidate a bounded local candidate. Only the differing suffix and coins
//! belong in the durable batch. Recovery still verifies the complete history.

use super::{coin_key, coin_value, journal, key, tip, write, Error, JournaledStore, WriteBatch};
use lolcoin_core::devnet::v2::branches::simulation::Outcome;
use lolcoin_core::devnet::v2::branches::Branch;
use lolcoin_core::devnet::v2::transfers;
use lolcoin_core::mempool::v2::Mempool;
use std::cmp::Ordering;

impl JournaledStore {
    /// Fetch one accepted block. Genesis is implicit and has no disk record.
    pub fn block(&self, height: u64) -> Result<Vec<u8>, Error> {
        if self.store.stopped {
            return Err(Error::ReopenRequired);
        }
        let db = &self.store.db;
        let index = key(b'i', &height.to_be_bytes());
        let hash = db.get(index)?.ok_or(Error::Inconsistent)?;
        db.get(key(b'b', &hash))?.ok_or(Error::Inconsistent)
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

    /// Rebuild the shared prefix locally. Only the suffix comes from the caller.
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
        let mut candidate = Branch::start(self.chain().origin())?;
        let mut active = Branch::start(self.chain().origin())?;
        for height in 1..=before.height {
            let block = self.block(height)?;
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

        let mut headers = Vec::with_capacity(blocks.len());
        for block in blocks {
            candidate.append_at(block, now)?;
            headers.push(candidate.chain().tip().clone());
        }
        let fork = active.compare(&candidate);
        match fork.work_order {
            Ordering::Greater => return Ok(Outcome::Lighter),
            Ordering::Equal => return Ok(Outcome::Equal),
            Ordering::Less => {}
        }
        let after = candidate.chain().checkpoint();
        let mut batch = WriteBatch::default();
        let mut pool = Mempool::new(candidate.chain().snapshot(), limit);
        for height in fork.common_height + 1..=before.height {
            let index = key(b'i', &height.to_be_bytes());
            let hash = db.get(&index)?.ok_or(Error::Inconsistent)?;
            // Detached parents must be available before pending children.
            if limit > 0 {
                for tx in transfers(&self.block(height)?)? {
                    let _ = pool.admit(tx);
                }
            }
            if height > after.height {
                batch.delete(index);
            }
            batch.delete(key(b'b', &hash));
            batch.delete(key(b'h', &hash));
        }
        for tx in pending.iter() {
            let _ = pool.admit(tx);
        }
        let next = pool.into_ordered();
        let start = (fork.common_height - base) as usize;
        for (i, header) in headers.iter().enumerate().skip(start) {
            let hash = header.hash();
            let height = base + i as u64 + 1;
            batch.put(key(b'b', &hash), &blocks[i]);
            batch.put(key(b'h', &hash), header.encode());
            batch.put(key(b'i', &height.to_be_bytes()), hash);
        }
        let old = self.chain().snapshot().coins;
        let new = candidate.chain().snapshot().coins;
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
        batch.put(b"tip", tip(after.height, &after.tip));

        // Any uncertain write requires a verified reopen before further changes.
        self.store.stopped = true;
        journal::switching(&self.journal, before, after)?;
        write(db, batch)?;
        journal::save(&self.journal, after, None)?;
        self.store.chain = candidate.into_chain();
        *pending = next;
        self.store.stopped = false;
        Ok(Outcome::Switched(fork))
    }
}
