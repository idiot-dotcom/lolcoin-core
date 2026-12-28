//! Rebuildable local view. Never used for spend authorization.
use super::payments::{mature, owns};
use super::{Error, Node};
use lolcoin_core::devnet::v2::NETWORK_ID;
use lolcoin_core::transfer::OutPoint;
use lolcoin_core::wire_v2::Transaction;
use std::collections::BTreeMap;

type Hash = [u8; 32];

struct Entry {
    height: u64,
    id: Hash,
    net: i128,
    kind: &'static str,
}

#[derive(Default)]
pub struct History {
    tip: Option<(u64, Hash)>,
    coins: BTreeMap<OutPoint, u64>,
    entries: Vec<Entry>,
    earned: u128,
    key: Option<Hash>,
}

fn transfer(
    raw: &[u8],
    height: u64,
    key: Hash,
    coins: &mut BTreeMap<OutPoint, u64>,
    entries: &mut Vec<Entry>,
) -> Result<(), Error> {
    let tx = Transaction::decode(raw).map_err(|_| Error::Inconsistent)?;
    let id = tx.txid(NETWORK_ID).map_err(|_| Error::Inconsistent)?;
    let mut net = 0i128;
    let mut spent = false;
    for input in tx.inputs {
        if let Some(amount) = coins.remove(&input.point) {
            spent = true;
            net -= i128::from(amount);
        }
    }
    for (index, out) in tx.outputs.iter().enumerate() {
        if owns(out, key) {
            let point = OutPoint {
                txid: id,
                index: index as u32,
            };
            coins.insert(point, out.amount);
            net += i128::from(out.amount);
        }
    }
    if spent || net != 0 {
        entries.push(Entry {
            height,
            id,
            net,
            kind: if spent { "spend" } else { "receive" },
        });
    }
    Ok(())
}

impl History {
    pub fn report(
        &mut self,
        node: &Node,
        key: Hash,
        offset: usize,
        tracked: Option<Hash>,
    ) -> Result<(), Error> {
        let chain = node.store.chain();
        let tip = chain.checkpoint();
        if tip.network != NETWORK_ID {
            return Err(Error::Inconsistent);
        }
        let stale = self.tip.is_some_and(|(h, id)| chain.hash_at(h) != Some(id));
        if self.key != Some(key) || stale {
            *self = Self::default();
            self.key = Some(key);
        }
        let start = self.tip.map_or(0, |(h, _)| h);
        let end = tip.height.min(start.saturating_add(64));
        for h in start + 1..=end {
            let block = node.store.block(h)?;
            let records = chain.records(h, &block).ok_or(Error::Inconsistent)?;
            let out = records.coin.output;
            if owns(&out, key) {
                self.earned += u128::from(out.amount);
                self.coins.insert(records.point, out.amount);
                self.entries.push(Entry {
                    height: h,
                    id: records.point.txid,
                    net: i128::from(out.amount),
                    kind: "reward",
                });
            }
            for raw in records.transfers {
                transfer(raw, h, key, &mut self.coins, &mut self.entries)?;
            }
            self.tip = Some((h, chain.hash_at(h).ok_or(Error::Inconsistent)?));
        }
        if end < tip.height {
            println!("scanning height={end} total={}", tip.height);
            return Ok(());
        }
        let mut pending = Vec::new();
        if !node.pending.is_empty() {
            let mut coins = self.coins.clone();
            for raw in &node.pending {
                transfer(raw, 0, key, &mut coins, &mut pending)?;
            }
        }
        let view = chain.snapshot();
        let mut immature = 0u128;
        for point in self.coins.keys() {
            let coin = view.coins.get(point).ok_or(Error::Inconsistent)?;
            if coin.coinbase && !mature(&view, coin) {
                immature += u128::from(coin.output.amount);
            }
        }
        let total = self.entries.len() + pending.len();
        let earned = self.earned;
        println!("history total={total} offset={offset} earned={earned} immature={immature}");
        let rows = pending.iter().rev().chain(self.entries.iter().rev());
        if let Some(id) = tracked {
            match rows.clone().find(|row| row.id == id) {
                Some(row) if row.height == 0 => println!("tracked pending"),
                Some(row) => println!("tracked confirmed {}", tip.height - row.height + 1),
                None => println!("tracked absent"),
            }
        }
        for row in rows.skip(offset).take(50) {
            let depth = if row.height == 0 {
                0
            } else {
                tip.height - row.height + 1
            };
            print!("entry kind={} net={} depth={depth} id=", row.kind, row.net);
            for byte in row.id {
                print!("{byte:02x}");
            }
            println!();
        }
        Ok(())
    }
}
