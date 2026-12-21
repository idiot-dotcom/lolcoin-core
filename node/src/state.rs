//! Bounded range exchange for the loopback lab. Work is always computed locally.

use lolcoin_storage::lab::{Node, HISTORY, MAX_BLOCKS};
use lolcoin_storage::Error;
use serde::{Deserialize, Serialize};

const MAX_ANCHORS: usize = 80;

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
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Page {
    network: [u8; 32],
    start: u64,
    tip: Point,
    base: Point,
    pub ports: Vec<u16>,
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
        let tip = Point::tip(node);
        let base = if self.known == Some(tip) {
            tip
        } else {
            let mut anchors = self.anchors.into_iter();
            let Some(point) = anchors.find(|p| chain.hash_at(p.height) == Some(p.hash)) else {
                return Ok(None);
            };
            point
        };
        let blocks = node.page(base.height)?;
        Ok(Some(Page {
            network,
            start: node.start,
            tip,
            base,
            ports,
            blocks,
            pending: node.transactions(),
        }))
    }
}

/// Per-peer state is discarded on timeout, disconnect or local tip change.
#[derive(Default)]
pub struct Download {
    local: Option<Point>,
    known: Option<Point>,
    requested: Vec<Point>,
    fork_base: Option<u64>,
    cursor: Option<Point>,
    bytes: Vec<u8>,
}

impl Download {
    pub fn poll(&mut self, node: &Node) -> Poll {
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
        }
        Poll {
            start: node.start,
            network: node.store.chain().checkpoint().network,
            port: node.port,
            known: self.known,
            anchors: self.requested.clone(),
        }
    }

    /// False means the caller must drop this download, including staged bytes.
    pub fn accept(&mut self, node: &mut Node, page: &Page) -> Result<bool, Error> {
        let local = Point::tip(node);
        if self.local != Some(local)
            || page.network != node.store.chain().checkpoint().network
            || page.start != node.start
            || page.ports.len() > 16
        {
            return Ok(false);
        }
        let requested = self.requested.contains(&page.base);
        if page.blocks.is_empty() {
            if page.tip != page.base || (!requested && self.known != Some(page.tip)) {
                return Ok(false);
            }
            if self.cursor.is_some() {
                return Ok(false);
            }
            self.known = Some(page.tip);
            return node.receive(&[], &page.pending, page.tip.hash);
        }
        if !requested {
            return Ok(false);
        }
        let Some((count, hash)) = Node::page_end(&page.blocks) else {
            return Ok(false);
        };
        let Some(height) = page.base.height.checked_add(count) else {
            return Ok(false);
        };
        let end = Point { height, hash };
        if height > page.tip.height || (height == page.tip.height && end != page.tip) {
            return Ok(false);
        }

        // Commit ordinary extensions page by page. A competing branch must
        // reach its advertised tip and pass full validation before switching.
        let base = self.fork_base.unwrap_or(page.base.height);
        if height.saturating_sub(base) > MAX_BLOCKS as u64
            || self.bytes.len() + page.blocks.len() > HISTORY
        {
            return Ok(false);
        }
        self.bytes.extend_from_slice(&page.blocks);
        self.known = None;
        if base < local.height && end != page.tip {
            self.fork_base = Some(base);
            self.cursor = Some(end);
            return Ok(true);
        }
        if !node.receive_suffix(base, &self.bytes, &page.pending, end.hash)? {
            return Ok(false);
        }
        let current = Point::tip(node);
        if current != local {
            println!("range base={base} end={height} local={}", current.height);
        }
        *self = Self::default();
        self.local = Some(current);
        if end == page.tip {
            self.known = Some(end);
        }
        Ok(true)
    }
}
