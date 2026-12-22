//! Durable intent for exactly one in-flight draft block.
//! Обе базы локальные. Совместный откат обеих копий здесь не обнаруживается.

use super::{tip, write, Chain, Checkpoint, Error, Options, Path, Store, WriteBatch, DB};
use super::{Origin, WriteTimes, TRACKED};

const RECORD: &[u8] = b"lolcoin/devnet-v2-draft1/checkpoint-1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Clean,
    NotApplied,
    Applied,
}

pub struct JournaledStore {
    pub(super) store: Store,
    pub(super) journal: DB,
}

pub(super) fn successor(before: Checkpoint, hash: [u8; 32]) -> Result<Checkpoint, Error> {
    let height = before.height.checked_add(1).ok_or(Error::Inconsistent)?;
    Ok(Checkpoint {
        network: before.network,
        height,
        tip: hash,
    })
}

pub(super) fn save(db: &DB, before: Checkpoint, pending: Option<[u8; 32]>) -> Result<(), Error> {
    let mut bytes = vec![u8::from(pending.is_some())];
    bytes.extend(before.network);
    bytes.extend(tip(before.height, &before.tip));
    if let Some(hash) = pending {
        bytes.extend(hash);
    }
    let mut batch = WriteBatch::default();
    batch.put(RECORD, bytes);
    write(db, batch)
}

pub(super) fn switching(db: &DB, before: Checkpoint, after: Checkpoint) -> Result<(), Error> {
    let mut bytes = vec![2];
    bytes.extend(before.network);
    bytes.extend(tip(before.height, &before.tip));
    bytes.extend(tip(after.height, &after.tip));
    let mut batch = WriteBatch::default();
    batch.put(RECORD, bytes);
    write(db, batch)
}

enum Intent {
    Clean,
    Append(Checkpoint),
    Switch(Checkpoint),
}

fn load(db: &DB) -> Result<(Checkpoint, Intent), Error> {
    let data = db.get(RECORD)?.ok_or(Error::Inconsistent)?;
    let (tag, data) = data.split_first().ok_or(Error::Inconsistent)?;
    let shape = (*tag, data.len());
    if !matches!(shape, (0, 72) | (1, 104) | (2, 112)) {
        return Err(Error::Inconsistent);
    }
    let before = Checkpoint {
        network: data[..32].try_into().unwrap(),
        height: u64::from_be_bytes(data[32..40].try_into().unwrap()),
        tip: data[40..72].try_into().unwrap(),
    };
    let pending = match *tag {
        0 => Intent::Clean,
        1 => Intent::Append(successor(before, data[72..].try_into().unwrap())?),
        _ => {
            let height = u64::from_be_bytes(data[72..80].try_into().unwrap());
            let after = Checkpoint {
                network: before.network,
                height,
                tip: data[80..].try_into().unwrap(),
            };
            if height == 0 || after.tip == before.tip {
                return Err(Error::Inconsistent);
            }
            Intent::Switch(after)
        }
    };
    Ok((before, pending))
}

impl JournaledStore {
    /// Create two fresh sibling databases. Never bootstrap from an existing tip.
    pub fn create(root: &Path) -> Result<Self, Error> {
        Self::create_for(root, Origin::Lab)
    }

    pub fn create_for(root: &Path, origin: Origin) -> Result<Self, Error> {
        std::fs::create_dir(root).map_err(Error::Directory)?;
        let mut options = Options::default();
        options.create_if_missing(true);
        options.set_error_if_exists(true);
        let journal = DB::open(&options, root.join("journal"))?;
        let store = Store::initialize(&root.join("db"), TRACKED, origin)?;
        save(&journal, store.chain().checkpoint(), None)?;
        Ok(Self { store, journal })
    }

    /// Never retry a block here. A reported sync failure can still leave it on disk.
    pub fn open(root: &Path, now: u64) -> Result<(Self, Recovery), Error> {
        Self::open_for(root, now, Origin::Lab)
    }

    pub fn open_for(root: &Path, now: u64, origin: Origin) -> Result<(Self, Recovery), Error> {
        let options = Options::default();
        let journal = DB::open(&options, root.join("journal"))?;
        let (before, pending) = load(&journal)?;
        let db = DB::open(&options, root.join("db"))?;
        let (expected, outcome) = match pending {
            Intent::Clean => (before, Recovery::Clean),
            Intent::Append(after) | Intent::Switch(after) => {
                let actual = db.get(b"tip")?.ok_or(Error::Inconsistent)?;
                if actual == tip(before.height, &before.tip) {
                    (before, Recovery::NotApplied)
                } else if actual == tip(after.height, &after.tip) {
                    (after, Recovery::Applied)
                } else {
                    return Err(Error::Inconsistent);
                }
            }
        };
        let store = Store::verify(db, expected, now, TRACKED, origin)?;
        let appended = matches!(pending, Intent::Append(_)) && outcome == Recovery::Applied;
        if appended && store.chain().tip().previous_hash != before.tip {
            return Err(Error::Inconsistent);
        }
        if outcome != Recovery::Clean {
            // Keep the intent intact on validation or flush failure.
            store.db.flush()?;
            save(&journal, expected, None)?;
        }
        Ok((Self { store, journal }, outcome))
    }

    pub fn chain(&self) -> &Chain {
        self.store.chain()
    }

    pub fn append_at(&mut self, block: &[u8], now: u64) -> Result<u128, Error> {
        let log = Some(&self.journal);
        self.store.append_inner(block, now, log, None)
    }

    pub fn append_timed(&mut self, block: &[u8], now: u64) -> Result<(u128, WriteTimes), Error> {
        let mut times = WriteTimes::default();
        let log = Some(&self.journal);
        let fees = self.store.append_inner(block, now, log, Some(&mut times))?;
        Ok((fees, times))
    }
}
