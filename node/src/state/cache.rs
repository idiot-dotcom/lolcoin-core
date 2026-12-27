//! Disposable header snapshot. RocksDB remains authoritative.
use super::*;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

const NAME: &str = "forks-v1.bin";
const MAGIC: [u8; 8] = *b"LOLFRK01";
const LIMIT: usize = 89 + FORKS * (80 + MAX_BLOCKS * HEADER_SIZE);

fn take<const N: usize>(input: &mut &[u8]) -> Option<[u8; N]> {
    let (value, rest) = input.split_first_chunk::<N>()?;
    *input = rest;
    Some(*value)
}

impl Point {
    fn encode(self, out: &mut Vec<u8>) {
        out.extend(self.height.to_be_bytes());
        out.extend(self.hash);
    }

    fn decode(input: &mut &[u8]) -> Option<Self> {
        Some(Self {
            height: u64::from_be_bytes(take(input)?),
            hash: take(input)?,
        })
    }
}

impl ForkIndex {
    pub fn save(&mut self, root: &Path, node: &Node) -> io::Result<()> {
        let local = Point::tip(node);
        self.prune(node, local);
        let path = root.join(NAME);
        if self.entries.is_empty() && !path.try_exists()? {
            return Ok(());
        }
        let mut out = MAGIC.to_vec();
        out.extend(node.store.chain().checkpoint().network);
        out.extend(node.start.to_be_bytes());
        local.encode(&mut out);
        out.push(self.entries.len() as u8);
        for fork in self.entries.iter().rev() {
            fork.anchor.encode(&mut out);
            fork.tip.encode(&mut out);
            out.extend_from_slice(fork.raw.as_flattened());
        }
        let tmp = root.join(format!("forks-v1.tmp-{}", std::process::id()));
        let mut file = File::create_new(&tmp)?;
        let result = (|| {
            file.write_all(&out)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    pub fn restore(root: &Path, node: &Node) -> Self {
        let path = root.join(NAME);
        let Ok(meta) = path.symlink_metadata() else {
            return Self::default();
        };
        let read = || {
            if !meta.is_file() || meta.len() > LIMIT as u64 {
                return None;
            }
            let mut data = Vec::new();
            let mut file = File::open(path).ok()?.take(LIMIT as u64 + 1);
            if file.read_to_end(&mut data).ok()? > LIMIT {
                return None;
            }
            Self::decode(&data, node)
        };
        if let Some(index) = read() {
            return index;
        }
        eprintln!("fork-cache ignored");
        Self::default()
    }

    fn decode(mut data: &[u8], node: &Node) -> Option<Self> {
        let chain = node.store.chain();
        let local = Point::tip(node);
        if take::<8>(&mut data)? != MAGIC
            || take::<32>(&mut data)? != chain.checkpoint().network
            || u64::from_be_bytes(take(&mut data)?) != node.start
            || Point::decode(&mut data)? != local
        {
            return None;
        }
        let count = take::<1>(&mut data)?[0] as usize;
        if count > FORKS {
            return None;
        }
        let mut index = Self {
            local: Some(local),
            entries: VecDeque::new(),
        };
        let now = clock(node.start);
        for _ in 0..count {
            let anchor = Point::decode(&mut data)?;
            let tip = Point::decode(&mut data)?;
            let length = tip.height.checked_sub(anchor.height)?;
            if !(1..=MAX_BLOCKS as u64).contains(&length)
                || anchor.height >= local.height
                || chain.hash_at(anchor.height) != Some(anchor.hash)
                || chain.hash_at(tip.height) == Some(tip.hash)
            {
                return None;
            }
            let mut preview = chain.preview(anchor.height, MAX_BLOCKS as u64)?;
            let mut raw = Vec::new();
            let mut hashes = VecDeque::new();
            for _ in 0..length {
                let bytes = take::<HEADER_SIZE>(&mut data)?;
                hashes.push_back(preview.push(&bytes, now)?);
                raw.push(bytes);
            }
            if hashes.back() != Some(&tip.hash)
                || hashes.front().copied() == chain.hash_at(anchor.height + 1)
                || preview.heavier()
            {
                return None;
            }
            index.remember(Fork {
                anchor,
                tip,
                checked_against: local,
                preview,
                raw,
                hashes,
            });
        }
        (data.is_empty() && index.entries.len() == count).then_some(index)
    }
}
