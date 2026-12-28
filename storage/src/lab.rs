//! Opt-in local experiment only. Demo signers are public and disposable.
mod demo;
mod history;
mod payments;

pub use history::History;
pub use lolcoin_core::devnet::v2::inspect::BlockPage;
pub use lolcoin_core::devnet::v2::mining::{worker_limit, Search};
pub use payments::Balance;

use crate::{Error, JournaledStore};
use lolcoin_core::devnet::v2::branches::simulation::Outcome;
pub use lolcoin_core::devnet::v2::headers::Preview;
use lolcoin_core::devnet::v2::Origin;
use lolcoin_core::mempool::v2::Mempool;
use lolcoin_core::policy::{Locks, Policy};
use lolcoin_core::policy_codec::Condition;
use lolcoin_core::wire::BLOCK_LIMIT;
pub use lolcoin_core::wire::HEADER_SIZE;
use lolcoin_core::wire_v2::Output;
use lolcoin_core::BLOCK_SUBSIDY;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const HISTORY: usize = 4 * BLOCK_LIMIT;
pub const PAGE_BLOCKS: usize = 32;
pub const PAGE_BYTES: usize = BLOCK_LIMIT + 4;
pub const MAX_BLOCKS: usize = 4096;
const POOL: usize = 256_000;
const MAX_PENDING: usize = 1024;

pub struct Node {
    pub store: JournaledStore,
    pub start: u64,
    pub port: u16,
    payout: Option<Output>,
    pub pending: Vec<Vec<u8>>,
}

pub fn clock(start: u64) -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(start)
}

fn add(out: &mut Vec<u8>, record: &[u8], limit: usize) -> bool {
    if out.len() + 4 + record.len() > limit {
        return false;
    }
    out.extend((record.len() as u32).to_be_bytes());
    out.extend(record);
    true
}

fn records(mut data: &[u8], limit: usize, count: usize, min: usize) -> Option<Vec<Vec<u8>>> {
    if data.len() > limit {
        return None;
    }
    let mut result = Vec::new();
    while !data.is_empty() {
        let (prefix, rest) = data.split_first_chunk::<4>()?;
        let size = u32::from_be_bytes(*prefix) as usize;
        if !(min..=BLOCK_LIMIT).contains(&size) || result.len() >= count {
            return None;
        }
        let (item, tail) = rest.split_at_checked(size)?;
        result.push(item.to_vec());
        data = tail;
    }
    Some(result)
}

fn debug(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn open(path: &Path, start: u64, origin: Origin) -> Result<JournaledStore, String> {
    let marker = path.join(match origin {
        Origin::Lab => "lab-start",
        Origin::Closed => "closed-v2-start",
    });
    if path.try_exists().map_err(debug)? {
        let saved = std::fs::read(marker).map_err(debug)?;
        if saved != start.to_be_bytes() {
            return Err("different lab start".into());
        }
        let (store, recovery) =
            JournaledStore::open_for(path, clock(start), origin).map_err(debug)?;
        println!("recovery={recovery:?}");
        Ok(store)
    } else {
        let store = JournaledStore::create_for(path, origin).map_err(debug)?;
        std::fs::write(marker, start.to_be_bytes()).map_err(debug)?;
        Ok(store)
    }
}

impl Node {
    pub fn launch(path: &Path, port: u16, start: u64) -> Result<Self, String> {
        Self::start(path, port, start, None)
    }

    pub fn closed(path: &Path, port: u16, start: u64, key: [u8; 32]) -> Result<Self, String> {
        let condition = Condition::new(&Policy {
            keys: &[key],
            threshold: 1,
            locks: Locks::default(),
        })
        .map_err(debug)?;
        Self::start(path, port, start, Some(condition))
    }

    fn start(
        path: &Path,
        port: u16,
        start: u64,
        payout: Option<Condition>,
    ) -> Result<Self, String> {
        if start == 0 || start > clock(0) {
            return Err("invalid lab start".into());
        }
        let origin = if payout.is_some() {
            Origin::Closed
        } else {
            Origin::Lab
        };
        let store = open(path, start, origin)?;
        Ok(Self {
            store,
            start,
            port,
            payout: payout.map(|condition| Output {
                amount: BLOCK_SUBSIDY,
                condition,
            }),
            pending: Vec::new(),
        })
    }

    pub fn history(&self) -> Result<Option<Vec<u8>>, Error> {
        let tip = self.store.chain().checkpoint();
        let mut blocks = Vec::new();
        if tip.height > MAX_BLOCKS as u64 {
            return Ok(None);
        }
        for height in 1..=tip.height {
            if !add(&mut blocks, &self.store.block(height)?, HISTORY) {
                return Ok(None);
            }
        }
        Ok(Some(blocks))
    }

    /// Read at most one page after a shared anchor. Leave room for a full block.
    pub fn page(&self, base: u64) -> Result<Vec<u8>, Error> {
        self.page_until(base, u64::MAX)
    }

    pub fn page_until(&self, base: u64, end: u64) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        let height = self.store.chain().checkpoint().height.min(end);
        let stop = height.min(base.saturating_add(PAGE_BLOCKS as u64));
        for h in base.saturating_add(1)..=stop {
            if !add(&mut bytes, &self.store.block(h)?, PAGE_BYTES) {
                break;
            }
        }
        Ok(bytes)
    }

    /// Check framing before buffering. The result is a cursor, not a validated tip.
    pub fn page_end(bytes: &[u8]) -> Option<(u64, [u8; 32])> {
        let hashes = Self::page_hashes(bytes)?;
        Some((hashes.len() as u64, *hashes.last()?))
    }

    pub fn page_hashes(bytes: &[u8]) -> Option<Vec<[u8; 32]>> {
        records(bytes, PAGE_BYTES, PAGE_BLOCKS, HEADER_SIZE)?
            .iter()
            .map(|block| lolcoin_core::devnet::v2::block_hash(block))
            .collect()
    }

    pub fn transactions(&self) -> Vec<u8> {
        let mut pending = Vec::new();
        for tx in self.pending.iter().take(MAX_PENDING) {
            if !add(&mut pending, tx, POOL + 4 * MAX_PENDING) {
                break;
            }
        }
        pending
    }

    /// Verify bounded, framed data before making the new history visible.
    pub fn receive(
        &mut self,
        history: &[u8],
        pending: &[u8],
        expected: [u8; 32],
    ) -> Result<bool, Error> {
        self.receive_suffix(0, history, pending, expected)
    }

    pub fn receive_suffix(
        &mut self,
        base: u64,
        history: &[u8],
        pending: &[u8],
        expected: [u8; 32],
    ) -> Result<bool, Error> {
        let Some(blocks) = records(history, HISTORY, MAX_BLOCKS, HEADER_SIZE) else {
            return Ok(false);
        };
        let Some(txs) = records(pending, POOL + 4 * MAX_PENDING, MAX_PENDING, 1) else {
            return Ok(false);
        };
        if let Some(last) = blocks.last() {
            if lolcoin_core::devnet::v2::block_hash(last) != Some(expected) {
                return Ok(false);
            }
            let now = clock(self.start);
            match self
                .store
                .consider_suffix(base, &blocks, now, &mut self.pending, POOL)
            {
                Ok(Outcome::Switched(fork)) => println!(
                    "sync common={} attached={}",
                    fork.common_height, fork.right_blocks
                ),
                Ok(_) => {}
                Err(Error::Block(_)) => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        let mut pool = Mempool::new(self.store.chain().snapshot(), POOL);
        for tx in self.pending.iter().chain(&txs) {
            let _ = pool.admit(tx);
        }
        self.pending = pool.into_ordered();
        Ok(true)
    }

    pub fn desktop_mine(&mut self, workers: usize) -> Result<Search, Error> {
        let chain = self.store.chain();
        let time = chain.tip().timestamp.saturating_add(60);
        let reward = self.payout.as_ref().ok_or(Error::Inconsistent)?;
        let mut pool = Mempool::new(chain.snapshot(), POOL);
        for tx in &self.pending {
            let _ = pool.admit(tx);
        }
        let batch = pool.select(POOL);
        let (block, stats) = chain.search(time, reward, &batch, workers)?;
        self.store.append_at(&block, clock(self.start))?;
        self.pending.clear();
        Ok(stats)
    }

    pub fn mine(&mut self) -> Result<(), Error> {
        let chain = self.store.chain();
        let time = chain.tip().timestamp.saturating_add(60);
        let demo_reward;
        let reward = match &self.payout {
            Some(output) => output,
            None => {
                demo_reward = demo::output(self.port, BLOCK_SUBSIDY);
                &demo_reward
            }
        };
        let mut pool = Mempool::new(chain.snapshot(), POOL);
        for tx in &self.pending {
            let _ = pool.admit(tx);
        }
        let batch = pool.select(POOL);
        let block = chain.mine_candidate(time, reward, &batch, 100_000)?;
        self.store.append_at(&block, clock(self.start))?;
        self.pending.clear();
        Ok(())
    }

    pub fn pay(&mut self, recipient: u16) -> Result<(), String> {
        if self.payout.is_some() {
            return Err("demo payments disabled on closed devnet".into());
        }
        let view = self.store.chain().snapshot();
        let tx = demo::payment(view, self.port, recipient)?;
        let mut pool = Mempool::new(self.store.chain().snapshot(), POOL);
        for raw in &self.pending {
            let _ = pool.admit(raw);
        }
        pool.admit(&tx).map_err(|e| format!("{e:?}"))?;
        self.pending = pool.into_ordered();
        Ok(())
    }

    pub fn block_page(&self, height: u64, offset: usize) -> Result<Option<BlockPage>, Error> {
        let chain = self.store.chain();
        if height > chain.checkpoint().height {
            return Ok(None);
        }
        let bytes = if height == 0 {
            Vec::new()
        } else {
            self.store.block(height)?
        };
        Ok(chain.inspect_block(height, &bytes, offset))
    }

    pub fn status(&self, peers: usize) {
        let tip = self.store.chain().checkpoint();
        use std::fmt::Write;
        let mut hash = String::new();
        for byte in tip.tip {
            write!(&mut hash, "{byte:02x}").expect("string write");
        }
        println!(
            "status height={} tip={hash} utxos={} pending={} peers={peers}",
            tip.height,
            self.store.chain().snapshot().coins.len(),
            self.pending.len()
        );
    }
}
