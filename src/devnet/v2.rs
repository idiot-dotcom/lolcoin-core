//! Isolated full-block experiment. No activation or migration from v1.
//! Используем историю заголовков Devnet, но отдельный набор монет.

pub mod branches;
pub mod headers;
pub mod inspect;
pub mod mining;
pub mod replay;
pub mod undo;

use super::{Hash, Header, BLOCK_LIMIT, HEADER_SIZE};
use crate::policy_codec::Condition;
use crate::transfer::OutPoint;
use crate::utxo_v2::{self, Changes, Coin, Snapshot, Utxos};
use crate::wire::merkle_root;
use crate::wire_v2::Output;
use crate::BLOCK_SUBSIDY;
use sha2::{Digest, Sha256};

/// Closed Devnet v2. The original lab keeps its v1 anchor.
pub const NETWORK_ID: Hash = [
    0x00, 0xba, 0xe9, 0xd7, 0x8a, 0x77, 0x70, 0x80, 0x65, 0xab, 0x89, 0x01, 0xa9, 0x48, 0xf0, 0x5b,
    0x7b, 0x88, 0xf9, 0xe5, 0x23, 0x02, 0x99, 0x18, 0x93, 0x0f, 0x9f, 0xc4, 0x18, 0x93, 0xc2, 0x7a,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Lab,
    Closed,
}

const REWARD: [u8; 5] = [0, 0, 0, 2, 1];

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Header(super::Error),
    Size,
    Root,
    Coinbase,
    Reward,
    Batch(utxo_v2::Error),
}

/// Validated delta borrowed only during persistence. Apply inserts before deletes:
/// an output created and spent in this block appears in both collections.
pub struct BlockUpdate<'a> {
    pub height: u64,
    pub header: &'a Header,
    pub created: &'a Utxos,
    pub spent: &'a std::collections::BTreeSet<OutPoint>,
}

pub struct Chain {
    history: super::Chain,
    coins: Utxos,
    recent: undo::Cache,
}

fn frame(block: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Error> {
    if bytes.is_empty() || bytes.len() > BLOCK_LIMIT.saturating_sub(block.len() + 4) {
        return Err(Error::Size);
    }
    block.extend((bytes.len() as u32).to_be_bytes());
    block.extend(bytes);
    Ok(())
}

fn transactions(mut body: &[u8]) -> Result<Vec<&[u8]>, Error> {
    let mut raw = Vec::new();
    while !body.is_empty() {
        let (size, rest) = body.split_first_chunk::<4>().ok_or(Error::Size)?;
        let len = u32::from_be_bytes(*size) as usize;
        // Даже минимальная транзакция содержит версию, тип, высоту/счётчики и выход.
        if len < 21 {
            return Err(Error::Size);
        }
        let (tx, tail) = rest.split_at_checked(len).ok_or(Error::Size)?;
        raw.push(tx);
        body = tail;
    }
    Ok(raw)
}

/// Header identifier for a transport hint. Full validation is still required.
pub fn block_hash(block: &[u8]) -> Option<Hash> {
    let (header, _) = block.split_first_chunk::<HEADER_SIZE>()?;
    Some(Header::decode(header).hash())
}

/// Extract transfers from an already accepted block, excluding its reward.
/// Framing alone does not authenticate the block or any transaction.
pub fn transfers(block: &[u8]) -> Result<Vec<&[u8]>, Error> {
    let records = transactions(block.get(HEADER_SIZE..).ok_or(Error::Size)?)?;
    let (_, batch) = records.split_first().ok_or(Error::Coinbase)?;
    Ok(batch.to_vec())
}

fn reward(bytes: &[u8], height: u64, network: Hash) -> Result<(OutPoint, Coin), Error> {
    let (prefix, policy) = bytes.split_first_chunk::<21>().ok_or(Error::Coinbase)?;
    if prefix[..5] != REWARD || prefix[5..13] != height.to_be_bytes() {
        return Err(Error::Coinbase);
    }
    let amount = u64::from_be_bytes(prefix[13..].try_into().unwrap());
    let condition = Condition::decode(policy).map_err(|_| Error::Coinbase)?;
    let txid = Sha256::new()
        .chain_update(b"LOLCOIN/COINBASE/V2/DRAFT1")
        .chain_update(network)
        .chain_update(bytes)
        .finalize()
        .into();
    let coin = Coin {
        output: Output { amount, condition },
        height,
        coinbase: true,
    };
    Ok((OutPoint { txid, index: 0 }, coin))
}

impl Chain {
    pub fn new() -> Result<Self, Error> {
        Self::start(Origin::Lab)
    }

    pub fn start(origin: Origin) -> Result<Self, Error> {
        let history = match origin {
            Origin::Lab => super::Chain::new().map_err(Error::Header)?,
            Origin::Closed => {
                let genesis = Header {
                    version: 2,
                    previous_hash: [0; 32],
                    root: merkle_root([0; 32], &[]).map_err(|_| Error::Root)?,
                    timestamp: 0,
                    nonce: 258,
                };
                if genesis.hash() != NETWORK_ID || NETWORK_ID > crate::genesis::DEVNET_POW_LIMIT {
                    return Err(Error::Root);
                }
                super::Chain {
                    network: NETWORK_ID,
                    headers: vec![genesis],
                    coins: Default::default(),
                }
            }
        };
        Ok(Self {
            history,
            coins: Utxos::new(),
            recent: undo::Cache::default(),
        })
    }

    pub fn origin(&self) -> Origin {
        if self.history.network_id() == NETWORK_ID {
            Origin::Closed
        } else {
            Origin::Lab
        }
    }

    pub fn tip(&self) -> &Header {
        self.history.tip()
    }

    /// Only validated headers can serve as anchors for a range request.
    pub fn hash_at(&self, height: u64) -> Option<Hash> {
        let index = usize::try_from(height).ok()?;
        self.history.headers.get(index).map(Header::hash)
    }

    pub fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            network: self.history.network_id(),
            height: self.history.height() + 1,
            previous_mtp: self.history.median_time_past(),
            coins: &self.coins,
        }
    }

    pub fn mine_candidate(
        &self,
        time: u64,
        payout: &Output,
        batch: &[&[u8]],
        attempts: u64,
    ) -> Result<Vec<u8>, Error> {
        let (mut block, header) = self.template(time, payout, batch)?;
        let target = self.history.target().map_err(Error::Header)?;
        let solved = header.mine(target, attempts).map_err(Error::Header)?;
        block[..HEADER_SIZE].copy_from_slice(&solved.encode());
        Ok(block)
    }

    fn template(
        &self,
        time: u64,
        payout: &Output,
        batch: &[&[u8]],
    ) -> Result<(Vec<u8>, Header), Error> {
        let view = self.snapshot();
        let mut first = REWARD.to_vec();
        first.extend(view.height.to_be_bytes());
        first.extend(payout.amount.to_be_bytes());
        first.extend(payout.condition.encode());
        let mut block = vec![0; HEADER_SIZE];
        frame(&mut block, &first)?;
        for tx in batch {
            frame(&mut block, tx)?;
        }
        let raw = transactions(&block[HEADER_SIZE..])?;
        let header = Header {
            version: 2,
            previous_hash: self.tip().hash(),
            root: merkle_root(view.network, &raw).map_err(|_| Error::Root)?,
            timestamp: time,
            nonce: 0,
        };
        Ok((block, header))
    }

    pub fn append_at(&mut self, block: &[u8], now: u64) -> Result<u128, Error> {
        self.append_with(block, now, |_| Ok(()))
    }

    /// Publish in memory only after the caller has persisted the whole batch.
    pub fn append_with<E: From<Error>>(
        &mut self,
        block: &[u8],
        now: u64,
        persist: impl FnOnce(BlockUpdate<'_>) -> Result<(), E>,
    ) -> Result<u128, E> {
        let (header, changes) = self.prepare_block(block, now)?;
        let target = self.history.target().map_err(Error::Header)?;
        persist(BlockUpdate {
            height: self.history.height() + 1,
            header: &header,
            created: &changes.created,
            spent: &changes.spent,
        })?;
        let fees = changes.fees;
        let delta = undo::Delta::apply(block, target, changes, &mut self.coins);
        self.history.headers.push(header);
        self.recent.push(delta);
        Ok(fees)
    }

    fn prepare_block(&self, block: &[u8], now: u64) -> Result<(Header, Changes), Error> {
        let header = self
            .history
            .check_header(block, now, 2)
            .map_err(Error::Header)?;
        let view = self.snapshot();
        let raw = transactions(&block[HEADER_SIZE..])?;
        let (first, batch) = raw.split_first().ok_or(Error::Coinbase)?;
        if merkle_root(view.network, &raw).map_err(|_| Error::Root)? != header.root {
            return Err(Error::Root);
        }
        let (point, coin) = reward(first, view.height, view.network)?;
        // Награда недоступна переводам своего блока. До проверки суммы ничего не пишем.
        let mut changes = if batch.is_empty() {
            Changes::default()
        } else {
            view.prepare(batch).map_err(Error::Batch)?
        };
        let paid = u128::from(coin.output.amount);
        let limit = changes.fees.checked_add(u128::from(BLOCK_SUBSIDY));
        if paid == 0 || paid > limit.ok_or(Error::Reward)? {
            return Err(Error::Reward);
        }
        if self.coins.contains_key(&point) || changes.created.contains_key(&point) {
            return Err(Error::Batch(utxo_v2::Error::Collision));
        }
        changes.created.insert(point, coin);
        Ok((header, changes))
    }
}
