//! Bounded read-only view of a block already accepted by this chain.
use super::{merkle_root, reward, transactions, Chain, Hash, Header, BLOCK_LIMIT, HEADER_SIZE};
use crate::wire_v2::Transaction;

const PAGE: usize = 32;

pub struct BlockPage {
    pub header: Header,
    pub reward: u64,
    pub transfers: usize,
    pub ids: Vec<Hash>,
}

impl Chain {
    /// Authenticate the stored body against the active header. Offset counts
    /// ordinary transfers only. Genesis has no stored body or subsidy.
    pub fn inspect_block(&self, height: u64, bytes: &[u8], offset: usize) -> Option<BlockPage> {
        let index = usize::try_from(height).ok()?;
        let header = self.history.headers.get(index)?.clone();
        if index == 0 {
            return (bytes.is_empty() && offset == 0).then_some(BlockPage {
                header,
                reward: 0,
                transfers: 0,
                ids: Vec::new(),
            });
        }
        if bytes.len() > BLOCK_LIMIT || !bytes.starts_with(&header.encode()) {
            return None;
        }
        let network = self.history.network_id();
        let records = transactions(&bytes[HEADER_SIZE..]).ok()?;
        if merkle_root(network, &records).ok()? != header.root {
            return None;
        }
        let (first, batch) = records.split_first()?;
        if offset != 0 && offset >= batch.len() {
            return None;
        }
        let (_, coin) = reward(first, height, network).ok()?;
        let mut ids = Vec::new();
        for raw in batch.iter().skip(offset).take(PAGE) {
            ids.push(Transaction::decode(raw).ok()?.txid(network).ok()?);
        }
        Some(BlockPage {
            header,
            reward: coin.output.amount,
            transfers: batch.len(),
            ids,
        })
    }
}
