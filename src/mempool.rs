//! Локальная очередь Devnet v1. Родители должны поступать раньше потомков.
//! Правила приёма в очередь не участвуют в проверке блоков.

use crate::devnet::Chain;
use crate::transfer::{Coin, OutPoint, Output, TransferError, Utxos};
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
    parents: BTreeSet<Txid>,
    outputs: Vec<Output>,
    inputs: Vec<OutPoint>,
}

pub struct Mempool {
    tip: [u8; 32],
    limit: usize,
    used: usize,
    entries: BTreeMap<Txid, Entry>,
    reserved: BTreeSet<OutPoint>,
    order: Vec<Txid>,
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
            order: Vec::new(),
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
        // Собираем только нужные выходы. Проверяем совпадения новых ссылок
        // с цепочкой до вызова общего валидатора на этом частичном снимке.
        let height = chain.height() + 1;
        let mut available = Utxos::new();
        let mut parents = BTreeSet::new();
        for point in &tx.inputs {
            if let Some(coin) = chain.utxos().get(point) {
                available.insert(*point, *coin);
            } else if let Some(parent) = self.entries.get(&point.txid) {
                if let Some(&output) = parent.outputs.get(point.index as usize) {
                    let coin = Coin {
                        output,
                        height,
                        coinbase: false,
                    };
                    available.insert(*point, coin);
                    parents.insert(point.txid);
                }
            }
        }
        for i in 0..tx.outputs.len() {
            let point = OutPoint {
                txid,
                index: i as u32,
            };
            if chain.utxos().contains_key(&point) {
                return Err(Error::Invalid(TransferError::Collision));
            }
        }
        let (_, fee) = tx
            .validate(network, height, &signatures, &available)
            .map_err(Error::Invalid)?;
        let entry = Entry {
            bytes: bytes.to_vec(),
            fee,
            parents,
            outputs: tx.outputs,
            inputs: tx.inputs,
        };
        self.order.push(txid);
        self.reserved.extend(entry.inputs.iter().copied());
        self.entries.insert(txid, entry);
        self.used += bytes.len();
        Ok(txid)
    }

    /// Бюджет задаётся после вычета заголовка, счётчика и фактической coinbase.
    pub fn select(&self, chain: &Chain, budget: usize) -> Result<Vec<&[u8]>, Error> {
        self.check_tip(chain)?;
        let budget = budget.min(BLOCK_LIMIT - HEADER_SIZE - 4 - 58);
        let ids = self.prioritized(budget);
        Ok(ids
            .iter()
            .map(|id| self.entries[id].bytes.as_slice())
            .collect())
    }

    /// Разовая очистка до заданного объёма без изменения лимита приёма.
    /// Сохраняем зависимости и освобождаем входы удалённых переводов.
    pub fn trim_to(&mut self, chain: &Chain, budget: usize) -> Result<Vec<Txid>, Error> {
        self.check_tip(chain)?;
        if self.used <= budget {
            return Ok(Vec::new());
        }
        let keep: BTreeSet<_> = self.prioritized(budget).into_iter().collect();
        let mut removed = Vec::new();
        for &id in &self.order {
            if !keep.contains(&id) {
                let entry = self.entries.remove(&id).expect("indexed entry");
                self.used -= entry.bytes.len();
                for point in entry.inputs {
                    self.reserved.remove(&point);
                }
                removed.push(id);
            }
        }
        self.order.retain(|id| keep.contains(id));
        Ok(removed)
    }

    // Для очистки применяем бюджет всей очереди, для майнинга — остаток блока.
    fn prioritized(&self, mut remaining: usize) -> Vec<Txid> {
        let mut entries: Vec<_> = self.entries.iter().collect();
        // Сравниваем дроби без округления. При лимите блока число входов меньше
        // 10 000, поэтому произведение суммы входов на длину помещается в u128.
        entries.sort_unstable_by(|(id_a, a), (id_b, b)| {
            let left = a.fee * b.bytes.len() as u128;
            let right = b.fee * a.bytes.len() as u128;
            right.cmp(&left).then_with(|| id_a.cmp(id_b))
        });
        // В очередь готовых попадают только переводы со всеми выбранными
        // родителями. Индекс в отсортированном массиве задаёт приоритет.
        let mut ready = BTreeSet::new();
        let mut children: BTreeMap<Txid, Vec<usize>> = BTreeMap::new();
        let mut pending = Vec::with_capacity(entries.len());
        for (rank, (_, entry)) in entries.iter().enumerate() {
            pending.push(entry.parents.len());
            if entry.parents.is_empty() {
                ready.insert(rank);
            }
            for id in &entry.parents {
                children.entry(*id).or_default().push(rank);
            }
        }
        let mut selected = Vec::new();
        while let Some(rank) = ready.pop_first() {
            let (id, entry) = entries[rank];
            if entry.bytes.len() > remaining {
                continue;
            }
            remaining -= entry.bytes.len();
            selected.push(*id);
            if let Some(ranks) = children.get(id) {
                for &child in ranks {
                    pending[child] -= 1;
                    if pending[child] == 0 {
                        ready.insert(child);
                    }
                }
            }
        }
        selected
    }

    /// После смены вершины заново проверяем переводы и возвращаем причины удаления.
    pub fn refresh(&mut self, chain: &Chain) -> Vec<(Txid, Error)> {
        let mut next = Self::new(chain, self.limit);
        let mut removed = Vec::new();
        // Порядок поступления сохраняет зависимости независимо от порядка txid.
        for &id in &self.order {
            let entry = &self.entries[&id];
            if let Err(error) = next.admit(chain, &entry.bytes) {
                removed.push((id, error));
            }
        }
        *self = next;
        removed
    }
}
