//! Full replay and replacement for small, trusted local experiments only.

use super::{coin_key, coin_value, journal, key, tip, write, Error, JournaledStore, WriteBatch};
use lolcoin_core::devnet::v2::branches::simulation::Outcome;
use lolcoin_core::devnet::v2::branches::Branch;
use std::cmp::Ordering;

impl JournaledStore {
    /// Supply a complete candidate from height one, excluding genesis.
    /// The mempool is volatile and must be refreshed by the caller.
    pub fn consider(&mut self, blocks: &[Vec<u8>], now: u64) -> Result<Outcome, Error> {
        if self.store.stopped {
            return Err(Error::ReopenRequired);
        }
        let before = self.chain().checkpoint();
        let db = &self.store.db;
        let mut active = Branch::new()?;
        let mut batch = WriteBatch::default();

        // Replay the current history to compute work without trusting disk counters.
        // Deletes are staged only. Later puts restore all shared records.
        for height in 1..=before.height {
            let index = key(b'i', &height.to_be_bytes());
            let hash = db.get(&index)?.ok_or(Error::Inconsistent)?;
            let name = key(b'b', &hash);
            let block = db.get(&name)?.ok_or(Error::Inconsistent)?;
            active.append_at(&block, now)?;
            if hash != active.chain().tip().hash() {
                return Err(Error::Inconsistent);
            }
            batch.delete(index);
            batch.delete(name);
            batch.delete(key(b'h', &hash));
        }
        if active.chain().checkpoint() != before {
            return Err(Error::Inconsistent);
        }
        for point in self.chain().snapshot().coins.keys() {
            batch.delete(coin_key(point));
        }

        let mut candidate = Branch::new()?;
        for block in blocks {
            candidate.append_at(block, now)?;
            let header = candidate.chain().tip();
            let hash = header.hash();
            let height = candidate.chain().checkpoint().height;
            batch.put(key(b'b', &hash), block);
            batch.put(key(b'h', &hash), header.encode());
            batch.put(key(b'i', &height.to_be_bytes()), hash);
        }
        let fork = active.compare(&candidate);
        match fork.work_order {
            Ordering::Greater => return Ok(Outcome::Lighter),
            Ordering::Equal => return Ok(Outcome::Equal),
            Ordering::Less => {}
        }
        let after = candidate.chain().checkpoint();
        for (point, coin) in candidate.chain().snapshot().coins {
            batch.put(coin_key(point), coin_value(coin));
        }
        batch.put(b"tip", tip(after.height, &after.tip));

        // Any uncertain write requires a verified reopen before further changes.
        self.store.stopped = true;
        journal::switching(&self.journal, before, after)?;
        write(db, batch)?;
        journal::save(&self.journal, after, None)?;
        self.store.chain = candidate.into_chain();
        self.store.stopped = false;
        Ok(Outcome::Switched(fork))
    }
}
