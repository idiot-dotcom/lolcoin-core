use libp2p::PeerId;
use lolcoin_core::devnet::v2::branches::simulation::Outcome;
use lolcoin_core::mempool::v2::Mempool;
use lolcoin_core::wire::{BLOCK_LIMIT, HEADER_SIZE};
use lolcoin_core::BLOCK_SUBSIDY;
use lolcoin_storage::{Error, JournaledStore};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::demo;

const HISTORY: usize = 4 * BLOCK_LIMIT;
const MAX_BLOCKS: usize = 4096;
const POOL: usize = 256_000;
const MAX_PENDING: usize = 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct Poll {
    pub network: [u8; 32],
    pub start: u64,
    pub port: u16,
    pub known: [u8; 32],
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub network: [u8; 32],
    pub start: u64,
    pub tip: [u8; 32],
    pub ports: Vec<u16>,
    #[serde(with = "serde_bytes")]
    pub blocks: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub pending: Vec<u8>,
}

pub struct Node {
    pub store: JournaledStore,
    pub start: u64,
    pub port: u16,
    pub pending: Vec<Vec<u8>>,
}

pub fn clock(start: u64) -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().saturating_sub(start)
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

impl Node {
    pub fn poll(&self, known: Option<[u8; 32]>) -> Poll {
        let tip = self.store.chain().checkpoint();
        Poll { network: tip.network, start: self.start, port: self.port, known: known.unwrap_or(tip.tip) }
    }

    pub fn answer(&self, request: Poll, ports: Vec<u16>) -> Result<Option<Snapshot>, Error> {
        let tip = self.store.chain().checkpoint();
        if request.network != tip.network || request.start != self.start {
            return Ok(None);
        }
        let mut blocks = Vec::new();
        if request.known != tip.tip {
            if tip.height > MAX_BLOCKS as u64 {
                return Ok(None);
            }
            for height in 1..=tip.height {
                if !add(&mut blocks, &self.store.block(height)?, HISTORY) {
                    return Ok(None);
                }
            }
        }
        let mut pending = Vec::new();
        for tx in self.pending.iter().take(MAX_PENDING) {
            if !add(&mut pending, tx, POOL + 4 * MAX_PENDING) {
                break;
            }
        }
        Ok(Some(Snapshot { network: tip.network, start: self.start, tip: tip.tip, ports, blocks, pending }))
    }

    pub fn receive(&mut self, data: &Snapshot, peer: PeerId) -> Result<bool, Error> {
        let local = self.store.chain().checkpoint();
        if data.start != self.start || data.network != local.network || data.ports.len() > 16 {
            return Ok(false);
        }
        let Some(blocks) = records(&data.blocks, HISTORY, MAX_BLOCKS, HEADER_SIZE) else {
            return Ok(false);
        };
        let Some(txs) = records(&data.pending, POOL + 4 * MAX_PENDING, MAX_PENDING, 1) else {
            return Ok(false);
        };
        if let Some(last) = blocks.last() {
            if lolcoin_core::devnet::v2::block_hash(last) != Some(data.tip) {
                return Ok(false);
            }
            let now = clock(self.start);
            match self.store.consider_with_pool(&blocks, now, &mut self.pending, POOL) {
                Ok(Outcome::Switched(fork)) => println!("sync peer={peer} common={} attached={}", fork.common_height, fork.right_blocks),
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

    pub fn mine(&mut self) -> Result<(), Error> {
        let chain = self.store.chain();
        let time = chain.tip().timestamp.saturating_add(60);
        let reward = demo::output(self.port, BLOCK_SUBSIDY);
        let mut pool = Mempool::new(chain.snapshot(), POOL);
        for tx in &self.pending {
            let _ = pool.admit(tx);
        }
        let batch = pool.select(POOL);
        let block = chain.mine_candidate(time, &reward, &batch, 100_000)?;
        self.store.append_at(&block, clock(self.start))?;
        self.pending.clear();
        Ok(())
    }

    pub fn pay(&mut self, recipient: u16) -> Result<(), String> {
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

    pub fn status(&self, peers: usize) {
        let tip = self.store.chain().checkpoint();
        use std::fmt::Write;
        let mut hash = String::new();
        for byte in tip.tip {
            write!(&mut hash, "{byte:02x}").expect("string write");
        }
        println!("status height={} tip={hash} utxos={} pending={} peers={peers}", tip.height, self.store.chain().snapshot().coins.len(), self.pending.len());
    }
}
