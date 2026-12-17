//! Локальная очередь Devnet v1. Принимает только подтверждённые входы.
//! Правила приёма в очередь не участвуют в проверке блоков.

use crate::devnet::Chain;
use crate::transfer::{OutPoint, TransferError};
use crate::wire::{Error as WireError, Transaction, BLOCK_LIMIT, HEADER_SIZE};
use std::collections::{BTreeMap, BTreeSet};

type Txid = [u8; 32];

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    StaleTip,
    Full,
    Coinbase,
    Duplicate,
    Conflict,
    Wire(WireError),
    Invalid(TransferError),
}

struct Entry {
    bytes: Vec<u8>,
    fee: u128,
}

pub struct Mempool {
    tip: [u8; 32],
    limit: usize,
    used: usize,
    entries: BTreeMap<Txid, Entry>,
    reserved: BTreeSet<OutPoint>,
}

impl Mempool {
    /// Лимит относится к сериализованным байтам без накладных расходов индексов.
    pub fn new(chain: &Chain, limit: usize) -> Self {
        Self {
            tip: chain.tip().hash(),
            limit,
            used: 0,
            entries: BTreeMap::new(),
            reserved: BTreeSet::new(),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }

    fn check_tip(&self, chain: &Chain) -> Result<(), Error> {
        if self.tip != chain.tip().hash() {
            return Err(Error::StaleTip);
        }
        Ok(())
    }

    pub fn admit(&mut self, chain: &Chain, bytes: &[u8]) -> Result<Txid, Error> {
        self.check_tip(chain)?;
        // Счётчик блока и минимальная coinbase занимают 4 и 58 байт.
        if bytes.len() > BLOCK_LIMIT - HEADER_SIZE - 4 - 58 {
            return Err(Error::Wire(WireError::Size));
        }
        if bytes.len() > self.limit - self.used {
            return Err(Error::Full);
        }
        let decoded = Transaction::decode(bytes).map_err(Error::Wire)?;
        let Transaction::Regular(tx, signatures) = decoded else {
            return Err(Error::Coinbase);
        };
        let network = chain.network_id();
        let txid = tx.txid(network).map_err(Error::Invalid)?;
        if self.entries.contains_key(&txid) {
            return Err(Error::Duplicate);
        }
        if tx.inputs.iter().any(|p| self.reserved.contains(p)) {
            return Err(Error::Conflict);
        }
        let (_, fee) = tx
            .validate(network, chain.height() + 1, &signatures, chain.utxos())
            .map_err(Error::Invalid)?;
        let entry = Entry {
            bytes: bytes.to_vec(),
            fee,
        };
        self.reserved.extend(tx.inputs);
        self.entries.insert(txid, entry);
        self.used += bytes.len();
        Ok(txid)
    }

    /// Бюджет задаётся после вычета заголовка, счётчика и фактической coinbase.
    pub fn select(&self, chain: &Chain, budget: usize) -> Result<Vec<&[u8]>, Error> {
        self.check_tip(chain)?;
        let mut remaining = budget.min(BLOCK_LIMIT - HEADER_SIZE - 4 - 58);
        let mut entries: Vec<_> = self.entries.iter().collect();
        // Сравниваем дроби без округления. При лимите блока число входов меньше
        // 10 000, поэтому произведение суммы входов на длину помещается в u128.
        entries.sort_unstable_by(|(id_a, a), (id_b, b)| {
            let left = a.fee * b.bytes.len() as u128;
            let right = b.fee * a.bytes.len() as u128;
            right.cmp(&left).then_with(|| id_a.cmp(id_b))
        });
        let mut selected = Vec::new();
        for (_, entry) in entries {
            if entry.bytes.len() <= remaining {
                remaining -= entry.bytes.len();
                selected.push(entry.bytes.as_slice());
            }
        }
        Ok(selected)
    }

    /// После смены вершины заново проверяем переводы и возвращаем причины удаления.
    pub fn refresh(&mut self, chain: &Chain) -> Vec<(Txid, Error)> {
        let mut next = Self::new(chain, self.limit);
        let mut removed = Vec::new();
        for (&id, entry) in &self.entries {
            if let Err(error) = next.admit(chain, &entry.bytes) {
                removed.push((id, error));
            }
        }
        *self = next;
        removed
    }
}
