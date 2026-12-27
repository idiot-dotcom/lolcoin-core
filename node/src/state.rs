//! Verify header windows before requesting the corresponding full blocks.

use lolcoin_storage::lab::{clock, Node, Preview, HEADER_SIZE, HISTORY, MAX_BLOCKS};
use lolcoin_storage::Error;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

mod cache;

const MAX_ANCHORS: usize = 80;
const WINDOW: usize = 128;
const FORKS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Point {
    height: u64,
    hash: [u8; 32],
}

impl Point {
    fn tip(node: &Node) -> Self {
        let tip = node.store.chain().checkpoint();
        Self {
            height: tip.height,
            hash: tip.tip,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Poll {
    network: [u8; 32],
    start: u64,
    pub port: u16,
    known: Option<Point>,
    anchors: Vec<Point>,
    stop: Option<Point>,
    bodies: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Page {
    network: [u8; 32],
    start: u64,
    tip: Point,
    base: Point,
    pub ports: Vec<u16>,
    #[serde(with = "serde_bytes")]
    headers: Vec<u8>,
    #[serde(with = "serde_bytes")]
    blocks: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pending: Vec<u8>,
}

impl Poll {
    pub fn compatible(&self, node: &Node) -> bool {
        let expected = node.store.chain().checkpoint().network;
        self.start == node.start && self.network == expected
    }

    pub fn answer(self, node: &Node, ports: Vec<u16>) -> Result<Option<Page>, Error> {
        let chain = node.store.chain();
        let network = chain.checkpoint().network;
        let count = self.anchors.len();
        if !self.compatible(node) || !(1..=MAX_ANCHORS).contains(&count) {
            return Ok(None);
        }
        let tip = self.stop.unwrap_or_else(|| Point::tip(node));
        if chain.hash_at(tip.height) != Some(tip.hash) || (self.bodies && self.stop.is_none()) {
            return Ok(None);
        }
        let base = if self.known == Some(tip) {
            tip
        } else {
            let mut anchors = self.anchors.into_iter();
            let Some(point) = anchors.find(|p| chain.hash_at(p.height) == Some(p.hash)) else {
                return Ok(None);
            };
            point
        };
        if base.height > tip.height {
            return Ok(None);
        }
        let mut headers = Vec::new();
        let mut blocks = Vec::new();
        if self.bodies {
            blocks = node.page_until(base.height, tip.height)?;
        } else {
            for offset in 1..=(tip.height - base.height).min(WINDOW as u64) {
                let bytes = chain
                    .header_bytes(base.height + offset)
                    .ok_or(Error::Inconsistent)?;
                headers.extend(bytes);
            }
        }
        let pending = if self.bodies || tip == base {
            node.transactions()
        } else {
            Vec::new()
        };
        Ok(Some(Page {
            network,
            start: node.start,
            tip,
            base,
            ports,
            headers,
            blocks,
            pending,
        }))
    }
}

/// Shared across connections and rebuilt from raw headers on startup. Only headers
/// are indexed here. No cached branch can bypass full block validation.
struct Fork {
    anchor: Point,
    tip: Point,
    checked_against: Point,
    preview: Preview,
    raw: Vec<[u8; HEADER_SIZE]>,
    hashes: VecDeque<[u8; 32]>,
}

#[derive(Default)]
pub struct ForkIndex {
    entries: VecDeque<Fork>,
    local: Option<Point>,
}

impl ForkIndex {
    fn prune(&mut self, node: &Node, local: Point) {
        if self.local == Some(local) {
            return;
        }
        let chain = node.store.chain();
        let changed = |old: Point| chain.hash_at(old.height) != Some(old.hash);
        if self.local.is_some_and(changed) {
            self.entries.clear();
        }
        self.entries.retain(|fork| {
            local.height.saturating_sub(fork.anchor.height) <= MAX_BLOCKS as u64
                && chain.hash_at(fork.anchor.height) == Some(fork.anchor.hash)
                && chain.hash_at(fork.tip.height) != Some(fork.tip.hash)
        });
        self.local = Some(local);
    }

    fn remember(&mut self, fork: Fork) {
        // An extended path supersedes its prefix, but siblings remain useful.
        self.entries.retain(|old| {
            if old.tip == fork.tip {
                return false;
            }
            if old.anchor != fork.anchor || old.tip.height > fork.tip.height {
                return true;
            }
            let Some(offset) = old.hashes.len().checked_sub(1) else {
                return false;
            };
            fork.hashes.get(offset) != Some(&old.tip.hash)
        });
        self.entries.push_front(fork);
        self.entries.truncate(FORKS);
    }

    pub fn report(&mut self, node: &Node) {
        self.prune(node, Point::tip(node));
        println!("forks count={} limit={FORKS}", self.entries.len());
        for fork in &self.entries {
            print!(
                "fork base={} height={} suffix_work={} hash=",
                fork.anchor.height,
                fork.tip.height,
                fork.preview.candidate_work()
            );
            for byte in fork.tip.hash {
                print!("{byte:02x}");
            }
            println!();
        }
    }
}

/// Per-peer state is discarded on timeout, disconnect or local tip change.
#[derive(Default)]
pub struct Download {
    local: Option<Point>,
    known: Option<Point>,
    requested: Vec<Point>,
    anchor: Option<Point>,
    stop: Option<Point>,
    preview: Option<Preview>,
    raw: Vec<[u8; HEADER_SIZE]>,
    expected: VecDeque<[u8; 32]>,
    bodies: bool,
    cursor: Option<Point>,
    bytes: Vec<u8>,
}

impl Download {
    pub fn in_progress(&self, node: &Node) -> bool {
        self.cursor.is_some() && self.local == Some(Point::tip(node))
    }

    pub fn poll(&mut self, node: &Node, index: &mut ForkIndex) -> Poll {
        let tip = Point::tip(node);
        if self.local != Some(tip) {
            *self = Self::default();
            self.local = Some(tip);
        }
        self.requested.clear();
        if let Some(cursor) = self.cursor {
            self.requested.push(cursor);
        } else {
            // Dense near the tip, exponential further back. Always include genesis.
            let mut height = tip.height;
            let mut step = 1u64;
            loop {
                let hash = node.store.chain().hash_at(height).expect("active height");
                self.requested.push(Point { height, hash });
                if height == 0 {
                    break;
                }
                if self.requested.len() >= 10 {
                    step = step.saturating_mul(2);
                }
                height = height.saturating_sub(step);
            }
            index.prune(node, tip);
            let room = MAX_ANCHORS.saturating_sub(self.requested.len());
            let tips = index.entries.iter().take(room).map(|fork| fork.tip);
            self.requested.splice(1..1, tips);
        }
        Poll {
            start: node.start,
            network: node.store.chain().checkpoint().network,
            port: node.port,
            known: self.known,
            anchors: self.requested.clone(),
            stop: self.stop,
            bodies: self.bodies,
        }
    }

    /// False means the caller must drop this download, including staged bytes.
    pub fn accept(
        &mut self,
        node: &mut Node,
        page: &Page,
        index: &mut ForkIndex,
    ) -> Result<bool, Error> {
        let local = Point::tip(node);
        if self.local != Some(local)
            || page.network != node.store.chain().checkpoint().network
            || page.start != node.start
            || page.ports.len() > 16
        {
            return Ok(false);
        }
        if self.stop.is_some_and(|stop| stop != page.tip) {
            return Ok(false);
        }
        if self.cursor.is_none() && page.base == page.tip {
            if !page.headers.is_empty() || !page.blocks.is_empty() {
                return Ok(false);
            }
            if !self.requested.contains(&page.base) && self.known != Some(page.tip) {
                return Ok(false);
            }
            self.known = Some(page.tip);
            return node.receive(&[], &page.pending, page.tip.hash);
        }
        if !self.requested.contains(&page.base) || page.base.height >= page.tip.height {
            return Ok(false);
        }
        if !self.bodies {
            return Ok(self.headers(node, page, local, index).is_some());
        }
        let Some(anchor) = self.anchor else {
            return Ok(false);
        };
        let Some(end) = self.match_blocks(page) else {
            return Ok(false);
        };
        if self.bytes.len() + page.blocks.len() > HISTORY {
            return Ok(false);
        }
        self.bytes.extend_from_slice(&page.blocks);
        if anchor != local && end != page.tip {
            self.cursor = Some(end);
            return Ok(true);
        }
        let base = anchor.height;
        if !node.receive_suffix(base, &self.bytes, &page.pending, end.hash)? {
            return Ok(false);
        }
        let current = Point::tip(node);
        if current != local {
            let height = end.height;
            println!("range base={base} end={height} local={}", current.height);
        }
        if end != page.tip && current == end {
            // Ordinary extensions may publish one page at a time.
            self.local = Some(end);
            self.cursor = Some(end);
            self.anchor = Some(end);
            self.bytes.clear();
        } else {
            *self = Self::default();
            self.local = Some(current);
            self.known = Some(page.tip);
        }
        Ok(true)
    }

    fn headers(
        &mut self,
        node: &Node,
        page: &Page,
        local: Point,
        index: &mut ForkIndex,
    ) -> Option<()> {
        let distance = page.tip.height.checked_sub(page.base.height)?;
        let count = distance.min(WINDOW as u64) as usize;
        if !page.blocks.is_empty() || page.headers.len() != count * HEADER_SIZE {
            return None;
        }
        let chain = node.store.chain();
        let mut headers = page.headers.as_chunks::<HEADER_SIZE>().0;
        if self.preview.is_none() {
            if chain.hash_at(page.base.height) != Some(page.base.hash) {
                // Entries can be evicted while the response is in flight.
                let fork = index.entries.iter().find(|f| f.tip == page.base)?;
                let mut preview = fork.preview.clone();
                if fork.checked_against != local {
                    preview.refresh(chain, MAX_BLOCKS as u64)?;
                }
                self.anchor = Some(fork.anchor);
                self.raw.clone_from(&fork.raw);
                self.expected.clone_from(&fork.hashes);
                self.preview = Some(preview);
                let reused = self.expected.len();
                println!("resume height={} reused={reused}", page.base.height);
            } else {
                // A sparse locator may precede the real split by many blocks.
                let mut base = page.base;
                while let Some(next) = headers.first() {
                    if chain.header_bytes(base.height + 1).as_ref() != Some(next) {
                        break;
                    }
                    base.height += 1;
                    base.hash = chain.hash_at(base.height)?;
                    headers = &headers[1..];
                }
                self.anchor = Some(base);
                if headers.is_empty() {
                    if base.height == page.tip.height {
                        if base != page.tip {
                            return None;
                        }
                        *self = Self::default();
                        self.local = Some(local);
                        self.known = Some(base);
                    } else {
                        self.stop = Some(page.tip);
                        self.cursor = Some(base);
                    }
                    return Some(());
                }
            }
        }
        let anchor = self.anchor?;
        // The remote tip is an untrusted hint. Limit the actual staged
        // suffix and allow a strictly heavier window to become our next stop.
        let mut end_height = page.base.height.checked_add(count as u64)?;
        if anchor != local {
            let room = MAX_BLOCKS.checked_sub(self.expected.len())?;
            if room == 0 {
                return None;
            }
            if headers.len() > room {
                end_height = end_height.checked_sub((headers.len() - room) as u64)?;
                headers = &headers[..room];
            }
        }
        if self.preview.is_none() {
            self.preview = Some(chain.preview(anchor.height, MAX_BLOCKS as u64)?);
        }
        let preview = self.preview.as_mut()?;
        let now = clock(node.start);
        for bytes in headers {
            self.expected.push_back(preview.push(bytes, now)?);
            if anchor != local {
                self.raw.push(*bytes);
            }
        }
        let end = Point {
            height: end_height,
            hash: *self.expected.back()?,
        };
        if end.height == page.tip.height && end != page.tip {
            return None;
        }
        self.known = None;
        if anchor != local && !preview.heavier() {
            index.remember(Fork {
                anchor,
                tip: end,
                checked_against: local,
                preview: preview.clone(),
                raw: self.raw.clone(),
                hashes: self.expected.clone(),
            });
        }
        if anchor != local && end != page.tip && !preview.heavier() {
            if self.expected.len() == MAX_BLOCKS {
                return None;
            }
            self.stop = Some(page.tip);
            self.cursor = Some(end);
        } else if preview.heavier() {
            self.bodies = true;
            self.preview = None;
            self.cursor = Some(anchor);
            self.stop = Some(end);
            println!("headers base={} end={} fetch", anchor.height, end.height);
        } else {
            // Equal work keeps the local tip. Do not fetch losing bodies.
            println!("headers base={} end={} skip", anchor.height, end.height);
            *self = Self::default();
            self.local = Some(local);
            self.known = Some(end);
        }
        Some(())
    }

    fn match_blocks(&mut self, page: &Page) -> Option<Point> {
        if !page.headers.is_empty() {
            return None;
        }
        let hashes = Node::page_hashes(&page.blocks)?;
        let end = Point {
            height: page.base.height.checked_add(hashes.len() as u64)?,
            hash: *hashes.last()?,
        };
        for hash in hashes {
            if self.expected.pop_front()? != hash {
                return None;
            }
        }
        if end.height > page.tip.height || self.expected.is_empty() != (end == page.tip) {
            return None;
        }
        Some(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_page_must_match_every_previewed_hash() {
        let mut blocks = Vec::new();
        for byte in [1, 2] {
            blocks.extend((HEADER_SIZE as u32).to_be_bytes());
            blocks.extend([byte; HEADER_SIZE]);
        }
        let hashes = Node::page_hashes(&blocks).unwrap();
        let mut page = Page {
            network: [0; 32],
            start: 1,
            tip: Point {
                height: 2,
                hash: hashes[1],
            },
            base: Point {
                height: 0,
                hash: [0; 32],
            },
            ports: Vec::new(),
            headers: Vec::new(),
            blocks,
            pending: Vec::new(),
        };
        let mut download = Download {
            expected: hashes.clone().into(),
            ..Download::default()
        };
        assert_eq!(download.match_blocks(&page), Some(page.tip));
        download.expected = hashes.into();
        page.blocks[4] ^= 1;
        assert!(download.match_blocks(&page).is_none());
    }
}
