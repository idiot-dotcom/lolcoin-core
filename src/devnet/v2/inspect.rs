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

pub struct Records<'a> {
    pub point: crate::transfer::OutPoint,
    pub coin: crate::utxo_v2::Coin,
    pub transfers: Vec<&'a [u8]>,
}

impl Chain {
    pub fn records<'a>(&self, height: u64, bytes: &'a [u8]) -> Option<Records<'a>> {
        let index = usize::try_from(height).ok()?;
        let header = self.history.headers.get(index)?;
        if height == 0 || bytes.len() > BLOCK_LIMIT || !bytes.starts_with(&header.encode()) {
            return None;
        }
        let network = self.history.network_id();
        let raw = transactions(&bytes[HEADER_SIZE..]).ok()?;
        if merkle_root(network, &raw).ok()? != header.root {
            return None;
        }
        let (first, batch) = raw.split_first()?;
        let (point, coin) = reward(first, height, network).ok()?;
        Some(Records {
            point,
            coin,
            transfers: batch.to_vec(),
        })
    }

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
        let records = self.records(height, bytes)?;
        let batch = records.transfers;
        let network = self.history.network_id();
        if offset != 0 && offset >= batch.len() {
            return None;
        }
        let mut ids = Vec::new();
        for raw in batch.iter().skip(offset).take(PAGE) {
            ids.push(Transaction::decode(raw).ok()?.txid(network).ok()?);
        }
        Some(BlockPage {
            header,
            reward: records.coin.output.amount,
            transfers: batch.len(),
            ids,
        })
    }
}
