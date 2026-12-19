#![forbid(unsafe_code)]
//! Experimental single-writer storage for the isolated draft v2 chain.

mod journal;

pub use journal::{JournaledStore, Recovery};

use lolcoin_core::devnet::v2::replay::Checkpoint;
use lolcoin_core::devnet::v2::{BlockUpdate, Chain, Error as BlockError};
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::utxo_v2::Coin;
use rocksdb::{Options, WriteBatch, WriteOptions, DB};
use std::path::Path;

const SCHEMA: &[u8] = b"lolcoin/devnet-v2-draft1/storage-1";

#[derive(Debug)]
pub enum Error {
    Directory(std::io::Error),
    Database(rocksdb::Error),
    Block(BlockError),
    Inconsistent,
    ReopenRequired,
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
    for (point, coin) in update.created {
        batch.put(coin_key(point), coin_value(coin));
    }
    // Deletes come last: an in-block child may already have spent its parent.
    for point in update.spent {
        batch.delete(coin_key(point));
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

pub struct Store {
    db: DB,
    chain: Chain,
    stopped: bool,
}

impl Store {
    /// Refuse existing directories, including an empty or damaged database.
    pub fn create(path: &Path) -> Result<Self, Error> {
        let chain = Chain::new()?;
        std::fs::create_dir(path).map_err(Error::Directory)?;
        let mut options = Options::default();
        options.create_if_missing(true);
        options.set_error_if_exists(true);
        let db = DB::open(&options, path)?;
        let genesis = chain.checkpoint();
        let mut batch = WriteBatch::default();
        batch.put(b"schema", SCHEMA);
        batch.put(b"network", genesis.network);
        batch.put(b"tip", tip(0, &genesis.tip));
        write(&db, batch)?;
        Ok(Self {
            db,
            chain,
            stopped: false,
        })
    }

    /// Revalidate every block against an independently supplied checkpoint.
    pub fn open(path: &Path, expected: Checkpoint, now: u64) -> Result<Self, Error> {
        let db = DB::open(&Options::default(), path)?;
        Self::verify(db, expected, now)
    }

    fn verify(db: DB, expected: Checkpoint, now: u64) -> Result<Self, Error> {
        let mut chain = Chain::new()?;
        if expected.network != chain.checkpoint().network {
            return Err(Error::Inconsistent);
        }
        require(&db, b"schema", SCHEMA)?;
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
        })
    }

    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    pub fn append_at(&mut self, block: &[u8], now: u64) -> Result<u128, Error> {
        self.append_inner(block, now, None)
    }

    fn append_inner(
        &mut self,
        block: &[u8],
        now: u64,
        journal: Option<&DB>,
    ) -> Result<u128, Error> {
        if self.stopped {
            return Err(Error::ReopenRequired);
        }
        let before = self.chain.checkpoint();
        let db = &self.db;
        let stopped = &mut self.stopped;
        self.chain.append_with(block, now, |update| {
            // A failed sync can have an uncertain outcome. Never retry blindly.
            *stopped = true;
            let hash = update.header.hash();
            if let Some(log) = journal {
                journal::save(log, before, Some(hash))?;
            }
            persist(db, block, update)?;
            if let Some(log) = journal {
                let after = journal::successor(before, hash)?;
                journal::save(log, after, None)?;
            }
            *stopped = false;
            Ok(())
        })
    }
}
