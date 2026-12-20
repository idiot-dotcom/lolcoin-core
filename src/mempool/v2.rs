//! Experimental v2 mempool bound to an immutable UTXO snapshot.
//! Не участвует в приёме блоков Devnet v1.

use super::{Entry, Queue, Txid};
use crate::transfer::OutPoint;
use crate::utxo_v2::{self, Coin, Snapshot};
use crate::wire::BLOCK_LIMIT;
use crate::wire_v2::{self, Transaction};
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Full,
    Duplicate,
    Conflict,
    Network,
    Wire(wire_v2::Error),
    Invalid(utxo_v2::Error),
}

pub struct Mempool<'a> {
    view: Snapshot<'a>,
    queue: Queue<Coin>,
}

impl<'a> Mempool<'a> {
    /// The byte limit counts encoded transfers only.
    pub fn new(view: Snapshot<'a>, limit: usize) -> Self {
        Self {
            view,
            queue: Queue::new(limit),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.queue.used
    }

    fn pending(&self, point: &OutPoint) -> Option<&Coin> {
        let parent = self.queue.entries.get(&point.txid)?;
        parent.outputs.get(point.index as usize)
    }

    /// Validate first, then reserve inputs and evict lower-rate leaves.
    pub fn admit(&mut self, bytes: &[u8]) -> Result<Txid, Error> {
        if bytes.len() > self.queue.limit {
            return Err(Error::Full);
        }
        let tx = Transaction::decode(bytes).map_err(Error::Wire)?;
        let id = tx.txid(self.view.network).map_err(Error::Wire)?;
        if self.queue.entries.contains_key(&id) {
            return Err(Error::Duplicate);
        }
        let mut parents = BTreeSet::new();
        for input in &tx.inputs {
            if self.queue.reserved.contains(&input.point) {
                return Err(Error::Conflict);
            }
            if self.pending(&input.point).is_some() {
                parents.insert(input.point.txid);
            }
        }
        let mut spent = BTreeSet::new();
        let fee = self
            .view
            .check(&tx, &mut spent, |p| self.pending(p))
            .map_err(Error::Invalid)?;
        // Повторяем порядок Snapshot::validate при повторном приёме родителя.
        for i in 0..tx.outputs.len() {
            let point = OutPoint {
                txid: id,
                index: i as u32,
            };
            if self.view.coins.contains_key(&point) {
                return Err(Error::Invalid(utxo_v2::Error::Collision));
            }
        }

        let outputs = tx
            .outputs
            .into_iter()
            .map(|output| Coin {
                output,
                height: self.view.height,
                coinbase: false,
            })
            .collect();
        let entry = Entry {
            bytes: bytes.to_vec(),
            fee,
            parents,
            outputs,
            inputs: spent.into_iter().collect(),
        };
        self.queue.insert(id, entry).map_err(|_| Error::Full)
    }

    /// Preserve admission order, including entries beyond one block's budget.
    pub(crate) fn into_ordered(self) -> Vec<Vec<u8>> {
        let mut entries = self.queue.entries;
        self.queue
            .order
            .into_iter()
            .map(|id| entries.remove(&id).expect("indexed entry").bytes)
            .collect()
    }

    /// Select parent-first transfers within the supplied payload budget.
    pub fn select(&self, budget: usize) -> Vec<&[u8]> {
        self.queue
            .prioritized(budget.min(BLOCK_LIMIT))
            .into_iter()
            .map(|id| self.queue.entries[&id].bytes.as_slice())
            .collect()
    }

    /// Revalidate in arrival order after a tip change on the same network.
    pub fn refresh(&mut self, view: Snapshot<'a>) -> Result<Vec<(Txid, Error)>, Error> {
        if self.view.network != view.network {
            return Err(Error::Network);
        }
        let mut next = Self::new(view, self.queue.limit);
        let mut removed = Vec::new();
        // Если родитель уже подтверждён, потомок найдёт его выход в новом снимке.
        for &id in &self.queue.order {
            let entry = &self.queue.entries[&id];
            if let Err(error) = next.admit(&entry.bytes) {
                removed.push((id, error));
            }
        }
        *self = next;
        Ok(removed)
    }
}
