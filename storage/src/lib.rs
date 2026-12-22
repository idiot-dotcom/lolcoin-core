#![forbid(unsafe_code)]
//! Experimental single-writer storage for the isolated draft v2 chain.

mod journal;
pub mod lab;
mod switch;

pub use journal::{JournaledStore, Recovery};

use lolcoin_core::devnet::v2::replay::Checkpoint;
use lolcoin_core::devnet::v2::{BlockUpdate, Chain, Error as BlockError, Origin};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::utxo_v2::Coin;
use rocksdb::{Options, WriteBatch, WriteOptions, DB};
use std::path::Path;
use std::time::{Duration, Instant};

const PLAIN: &[u8] = b"lolcoin/devnet-v2-draft1/plain-2";
const TRACKED: &[u8] = b"lolcoin/devnet-v2-draft1/tracked-2";
const LEGACY: &[u8] = b"lolcoin/devnet-v2-draft1/storage-1";

#[derive(Debug)]
pub enum Error {
    Directory(std::io::Error),
    Database(rocksdb::Error),
    Block(BlockError),
    Inconsistent,
    ReopenRequired,
    LegacyReadOnly,
}

impl From<rocksdb::Error> for Error {
    fn from(error: rocksdb::Error) -> Self {
        Self::Database(error)
    }
}

impl From<BlockError> for Error {
    fn from(error: BlockError) -> Self {
        Self::Block(error)
    }
}

fn key(tag: u8, suffix: &[u8]) -> Vec<u8> {
    let mut bytes = vec![tag];
    bytes.extend(suffix);
    bytes
}

fn coin_key(point: &OutPoint) -> Vec<u8> {
    let mut bytes = key(b'u', &point.txid);
    bytes.extend(point.index.to_be_bytes());
    bytes
}

fn coin_value(coin: &Coin) -> Vec<u8> {
    let mut bytes = coin.height.to_be_bytes().to_vec();
    bytes.push(u8::from(coin.coinbase));
    bytes.extend(coin.output.amount.to_be_bytes());
    bytes.extend(coin.output.condition.encode());
    bytes
}

fn tip(height: u64, hash: &[u8]) -> Vec<u8> {
    let mut bytes = height.to_be_bytes().to_vec();
    bytes.extend(hash);
    bytes
}

fn write(db: &DB, batch: WriteBatch) -> Result<(), Error> {
    let mut options = WriteOptions::default();
    options.set_sync(true);
    db.write_opt(batch, &options)?;
    Ok(())
}

fn persist(db: &DB, block: &[u8], update: BlockUpdate<'_>) -> Result<(), Error> {
    let hash = update.header.hash();
    let mut batch = WriteBatch::default();
    batch.put(key(b'b', &hash), block);
    batch.put(key(b'h', &hash), update.header.encode());
    batch.put(key(b'i', &update.height.to_be_bytes()), hash);
    // A validated new outpoint cannot exist in the previous state. If spent
    // immediately, neither an insert nor a tombstone belongs in the batch.
    for (point, coin) in update.created {
        if !update.spent.contains(point) {
            batch.put(coin_key(point), coin_value(coin));
        }
    }
    for point in update.spent {
        if !update.created.contains_key(point) {
            batch.delete(coin_key(point));
        }
    }
    batch.put(b"tip", tip(update.height, &hash));
    write(db, batch)
}

fn require(db: &DB, name: &[u8], expected: &[u8]) -> Result<(), Error> {
    if db.get(name)?.as_deref() != Some(expected) {
        return Err(Error::Inconsistent);
    }
    Ok(())
}

/// Elapsed time inside the three synchronous write stages, excluding validation.
#[derive(Default, Debug)]
pub struct WriteTimes {
    pub intent: Duration,
    pub main: Duration,
    pub confirm: Duration,
}

pub struct Store {
    db: DB,
    chain: Chain,
    stopped: bool,
    read_only: bool,
}

impl Store {
    /// Refuse existing directories, including an empty or damaged database.
    pub fn create(path: &Path) -> Result<Self, Error> {
        Self::initialize(path, PLAIN, Origin::Lab)
    }

    fn initialize(path: &Path, schema: &[u8], origin: Origin) -> Result<Self, Error> {
        let chain = Chain::start(origin)?;
        std::fs::create_dir(path).map_err(Error::Directory)?;
        let mut options = Options::default();
        options.create_if_missing(true);
        options.set_error_if_exists(true);
        let db = DB::open(&options, path)?;
        let genesis = chain.checkpoint();
        let mut batch = WriteBatch::default();
        batch.put(b"schema", schema);
        batch.put(b"network", genesis.network);
        batch.put(b"tip", tip(0, &genesis.tip));
        write(&db, batch)?;
        Ok(Self {
            db,
            chain,
            stopped: false,
            read_only: false,
        })
    }

    /// Revalidate every block against an independently supplied checkpoint.
    pub fn open(path: &Path, expected: Checkpoint, now: u64) -> Result<Self, Error> {
        let db = DB::open(&Options::default(), path)?;
        Self::verify(db, expected, now, PLAIN, Origin::Lab)
    }

    fn verify(
        db: DB,
        expected: Checkpoint,
        now: u64,
        mode: &[u8],
        origin: Origin,
    ) -> Result<Self, Error> {
        let mut chain = Chain::start(origin)?;
        if expected.network != chain.checkpoint().network {
            return Err(Error::Inconsistent);
        }
        let schema = db.get(b"schema")?.ok_or(Error::Inconsistent)?;
        if schema != mode && schema != LEGACY {
            return Err(Error::Inconsistent);
        }
        // Legacy files lack a mode tag. Only an independently verified journal
        // can authorize continuing a legacy chain without explicit migration.
        let read_only = schema == LEGACY && mode == PLAIN;
        require(&db, b"network", &expected.network)?;
        require(&db, b"tip", &tip(expected.height, &expected.tip))?;
        for height in 1..=expected.height {
            let index = key(b'i', &height.to_be_bytes());
            let hash = db.get(index)?.ok_or(Error::Inconsistent)?;
            if hash.len() != 32 {
                return Err(Error::Inconsistent);
            }
            let block = db.get(key(b'b', &hash))?.ok_or(Error::Inconsistent)?;
            chain.append_at(&block, now)?;
            if hash != chain.tip().hash() {
                return Err(Error::Inconsistent);
            }
            require(&db, &key(b'h', &hash), &chain.tip().encode())?;
        }
        if chain.checkpoint() != expected {
            return Err(Error::Inconsistent);
        }
        let coins = chain.snapshot().coins;
        for (point, coin) in coins {
            require(&db, &coin_key(point), &coin_value(coin))?;
        }
        // All required keys were checked above. Extra keys indicate stale data.
        let mut count = 0u128;
        // Count keys without copying all block values into Rust a second time.
        let mut iter = db.raw_iterator();
        iter.seek_to_first();
        while iter.valid() {
            count += 1;
            iter.next();
        }
        iter.status()?;
        drop(iter);
        if count != 3 + 3 * u128::from(expected.height) + coins.len() as u128 {
            return Err(Error::Inconsistent);
        }
        Ok(Self {
            db,
            chain,
            stopped: false,
            read_only,
        })
    }

    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    pub fn append_at(&mut self, block: &[u8], now: u64) -> Result<u128, Error> {
        self.append_inner(block, now, None, None)
    }

    fn append_inner(
        &mut self,
        block: &[u8],
        now: u64,
        journal: Option<&DB>,
        timing: Option<&mut WriteTimes>,
    ) -> Result<u128, Error> {
        if self.read_only {
            return Err(Error::LegacyReadOnly);
        }
        if self.stopped {
            return Err(Error::ReopenRequired);
        }
        let before = self.chain.checkpoint();
        let db = &self.db;
        let stopped = &mut self.stopped;
        self.chain.append_with(block, now, |update| {
            // A failed sync can have an uncertain outcome. Never retry blindly.
            *stopped = true;
            if let Some(log) = journal {
                let hash = update.header.hash();
                let after = journal::successor(before, hash)?;
                let start = timing.as_ref().map(|_| Instant::now());
                journal::save(log, before, Some(hash))?;
                let prepared = start.map(|_| Instant::now());
                persist(db, block, update)?;
                let committed = start.map(|_| Instant::now());
                journal::save(log, after, None)?;
                let clocks = (timing, start, prepared, committed);
                if let (Some(t), Some(a), Some(b), Some(c)) = clocks {
                    t.intent = b - a;
                    t.main = c - b;
                    t.confirm = c.elapsed();
                }
            } else {
                persist(db, block, update)?;
            }
            *stopped = false;
            Ok(())
        })
    }
}
