//! Локальная очередь Devnet v1. Родители должны поступать раньше потомков.
//! Правила приёма в очередь не участвуют в проверке блоков.

use crate::devnet::Chain;
use crate::policy::SpendContext;
use crate::transfer::{Coin, OutPoint, Output, TransferError, Utxos};
use crate::wire::{Error as WireError, Transaction, BLOCK_LIMIT, HEADER_SIZE};
use std::collections::{BTreeMap, BTreeSet};

pub mod v2;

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

struct Entry<O> {
    bytes: Vec<u8>,
    fee: u128,
    parents: BTreeSet<Txid>,
    outputs: Vec<O>,
    inputs: Vec<OutPoint>,
}

impl<O> Entry<O> {
    // При лимите блока менее 10 000 входов. Произведение суммы на размер
    // помещается в u128 и позволяет сравнить ставки без округления.
    fn rate_cmp(&self, other: &Self) -> std::cmp::Ordering {
        let left = self.fee * other.bytes.len() as u128;
        let right = other.fee * self.bytes.len() as u128;
        left.cmp(&right)
    }
}

struct Queue<O> {
    limit: usize,
    used: usize,
    entries: BTreeMap<Txid, Entry<O>>,
    reserved: BTreeSet<OutPoint>,
    order: Vec<Txid>,
}

impl<O> Queue<O> {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            used: 0,
            entries: BTreeMap::new(),
            reserved: BTreeSet::new(),
            order: Vec::new(),
        }
    }

    fn insert(&mut self, txid: Txid, entry: Entry<O>) -> Result<Txid, Error> {
        let free = self.limit - self.used;
        if entry.bytes.len() > free {
            let victims = self.eviction_plan(&entry, entry.bytes.len() - free)?;
            self.remove_entries(&victims);
        }
        self.order.push(txid);
        self.reserved.extend(entry.inputs.iter().copied());
        self.used += entry.bytes.len();
        self.entries.insert(txid, entry);
        Ok(txid)
    }

    fn remove_entries(&mut self, ids: &[Txid]) {
        for id in ids {
            let entry = self.entries.remove(id).expect("indexed entry");
            self.used -= entry.bytes.len();
            for point in entry.inputs {
                self.reserved.remove(&point);
            }
        }
        self.order.retain(|id| self.entries.contains_key(id));
    }

    // План строится без изменения очереди. Родители нового перевода также
    // имеют потомка, поэтому их и всех их предков нельзя удалить.
    fn eviction_plan(&self, incoming: &Entry<O>, mut needed: usize) -> Result<Vec<Txid>, Error> {
        let entries = self.ranked();
        let mut ranks = BTreeMap::new();
        for (rank, &(id, _)) in entries.iter().enumerate() {
            ranks.insert(*id, rank);
        }
        let mut children = vec![0usize; entries.len()];
        for entry in self.entries.values().chain(std::iter::once(incoming)) {
            for parent in &entry.parents {
                children[ranks[parent]] += 1;
            }
        }
        let mut leaves = BTreeSet::new();
        for (rank, &count) in children.iter().enumerate() {
            if count == 0 {
                leaves.insert(rank);
            }
        }
        let mut victims = Vec::new();
        while let Some(rank) = leaves.pop_last() {
            let (id, entry) = entries[rank];
            if !incoming.rate_cmp(entry).is_gt() {
                break;
            }
            victims.push(*id);
            if entry.bytes.len() >= needed {
                return Ok(victims);
            }
            needed -= entry.bytes.len();
            for parent in &entry.parents {
                let index = ranks[parent];
                children[index] -= 1;
                if children[index] == 0 {
                    leaves.insert(index);
                }
            }
        }
        Err(Error::Full)
    }

    fn ranked(&self) -> Vec<(&Txid, &Entry<O>)> {
        let mut entries: Vec<_> = self.entries.iter().collect();
        entries.sort_unstable_by(|(id_a, a), (id_b, b)| {
            let by_rate = b.rate_cmp(a);
            by_rate.then_with(|| id_a.cmp(id_b))
        });
        entries
    }

    // Для очистки применяем бюджет всей очереди, для майнинга — остаток блока.
    fn prioritized(&self, mut remaining: usize) -> Vec<Txid> {
        let entries = self.ranked();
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
}

pub struct Mempool {
    tip: [u8; 32],
    queue: Queue<Output>,
}

impl Mempool {
    /// Лимит относится к сериализованным байтам без накладных расходов индексов.
    pub fn new(chain: &Chain, limit: usize) -> Self {
        Self {
            tip: chain.tip().hash(),
            queue: Queue::new(limit),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.queue.used
    }

    fn check_tip(&self, chain: &Chain) -> Result<(), Error> {
        if self.tip != chain.tip().hash() {
            return Err(Error::StaleTip);
        }
        Ok(())
    }

    fn parent_coin(&self, point: &OutPoint, height: u64) -> Option<Coin> {
        let parent = self.queue.entries.get(&point.txid)?;
        let output = *parent.outputs.get(point.index as usize)?;
        Some(Coin {
            output,
            height,
            coinbase: false,
        })
    }

    /// Preview the next spend without reserving an input or admitting a transfer.
    /// Неподтверждённый родитель и потомок могут войти в один блок.
    pub fn spend_context(
        &self,
        chain: &Chain,
        point: &OutPoint,
    ) -> Result<Option<SpendContext>, Error> {
        self.check_tip(chain)?;
        if self.queue.reserved.contains(point) {
            return Err(Error::Conflict);
        }
        if let Some(context) = chain.spend_context(point) {
            return Ok(Some(context));
        }
        let parent = self.parent_coin(point, chain.height() + 1);
        Ok(parent.map(|coin| chain.context_for_coin(&coin)))
    }

    pub fn admit(&mut self, chain: &Chain, bytes: &[u8]) -> Result<Txid, Error> {
        self.check_tip(chain)?;
        // Счётчик блока и минимальная coinbase занимают 4 и 58 байт.
        if bytes.len() > BLOCK_LIMIT - HEADER_SIZE - 4 - 58 {
            return Err(Error::Wire(WireError::Size));
        }
        if bytes.len() > self.queue.limit {
            return Err(Error::Full);
        }
        let decoded = Transaction::decode(bytes).map_err(Error::Wire)?;
        let Transaction::Regular(tx, signatures) = decoded else {
            return Err(Error::Coinbase);
        };
        let network = chain.network_id();
        let txid = tx.txid(network).map_err(Error::Invalid)?;
        if self.queue.entries.contains_key(&txid) {
            return Err(Error::Duplicate);
        }
        if tx.inputs.iter().any(|p| self.queue.reserved.contains(p)) {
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
            } else if let Some(coin) = self.parent_coin(point, height) {
                available.insert(*point, coin);
                parents.insert(point.txid);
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
        self.queue.insert(txid, entry)
    }

    /// Бюджет задаётся после вычета заголовка, счётчика и фактической coinbase.
    pub fn select(&self, chain: &Chain, budget: usize) -> Result<Vec<&[u8]>, Error> {
        self.check_tip(chain)?;
        let budget = budget.min(BLOCK_LIMIT - HEADER_SIZE - 4 - 58);
        let ids = self.queue.prioritized(budget);
        Ok(ids
            .iter()
            .map(|id| self.queue.entries[id].bytes.as_slice())
            .collect())
    }

    /// Разовая очистка до заданного объёма без изменения лимита приёма.
    /// Сохраняем зависимости и освобождаем входы удалённых переводов.
    pub fn trim_to(&mut self, chain: &Chain, budget: usize) -> Result<Vec<Txid>, Error> {
        self.check_tip(chain)?;
        if self.queue.used <= budget {
            return Ok(Vec::new());
        }
        let keep: BTreeSet<_> = self.queue.prioritized(budget).into_iter().collect();
        let removed: Vec<_> = self
            .queue
            .order
            .iter()
            .copied()
            .filter(|id| !keep.contains(id))
            .collect();
        self.queue.remove_entries(&removed);
        Ok(removed)
    }

    /// После смены вершины заново проверяем переводы и возвращаем причины удаления.
    pub fn refresh(&mut self, chain: &Chain) -> Vec<(Txid, Error)> {
        let mut next = Self::new(chain, self.queue.limit);
        let mut removed = Vec::new();
        // Порядок поступления сохраняет зависимости независимо от порядка txid.
        for &id in &self.queue.order {
            let entry = &self.queue.entries[&id];
            if let Err(error) = next.admit(chain, &entry.bytes) {
                removed.push((id, error));
            }
        }
        *self = next;
        removed
    }
}
