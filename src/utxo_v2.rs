//! Experimental validation against a fixed v2 UTXO snapshot.
//! Новые выходы не публикуются до согласования идентификатора перевода.

use crate::policy::SpendContext;
use crate::policy_signing::{self, Input, Signing};
use crate::transfer::OutPoint;
use crate::wire::BLOCK_LIMIT;
use crate::wire_v2::{self, Output, Transaction};
use std::collections::{BTreeMap, BTreeSet};

pub struct Coin {
    pub output: Output,
    pub height: u64,
    pub coinbase: bool,
}

pub type Utxos = BTreeMap<OutPoint, Coin>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    TooLarge,
    Wire(wire_v2::Error),
    Duplicate,
    Missing,
    InvalidAmount,
    Overflow,
    Overspend,
    Signing(policy_signing::Error),
}

pub struct Snapshot<'a> {
    pub network: [u8; 32],
    pub height: u64,
    pub previous_mtp: u64,
    pub coins: &'a Utxos,
}

fn add(total: u128, amount: u64) -> Result<u128, Error> {
    if amount == 0 {
        return Err(Error::InvalidAmount);
    }
    total.checked_add(u128::from(amount)).ok_or(Error::Overflow)
}

fn signing_output(output: &Output) -> policy_signing::Output<'_> {
    policy_signing::Output {
        amount: output.amount,
        condition: &output.condition,
    }
}

impl Snapshot<'_> {
    /// Validate a non-empty batch of independent transfers and return total fees.
    /// Ссылки на выходы других переводов пакета пока не поддерживаются.
    pub fn validate(&self, batch: &[&[u8]]) -> Result<u128, Error> {
        if batch.is_empty() {
            return Err(Error::Empty);
        }
        // Проверяем общий бюджет до разбора подписей и выделения памяти.
        let mut remaining = BLOCK_LIMIT;
        for bytes in batch {
            if bytes.is_empty() {
                return Err(Error::Empty);
            }
            remaining = remaining.checked_sub(bytes.len()).ok_or(Error::TooLarge)?;
        }

        // Резервирование ограничено этим вызовом. При отказе оно исчезает целиком.
        let mut seen = BTreeSet::new();
        let mut fees = 0u128;
        for bytes in batch {
            let tx = Transaction::decode(bytes).map_err(Error::Wire)?;
            let fee = self.check(&tx, &mut seen)?;
            fees = fees.checked_add(fee).ok_or(Error::Overflow)?;
        }
        Ok(fees)
    }

    fn check(&self, tx: &Transaction, seen: &mut BTreeSet<OutPoint>) -> Result<u128, Error> {
        let mut sources = Vec::with_capacity(tx.inputs.len());
        let mut contexts = Vec::with_capacity(tx.inputs.len());
        let mut available = 0;
        for input in &tx.inputs {
            let point = input.point;
            if !seen.insert(point) {
                return Err(Error::Duplicate);
            }
            let coin = self.coins.get(&point).ok_or(Error::Missing)?;
            available = add(available, coin.output.amount)?;
            sources.push(Input {
                point,
                previous: signing_output(&coin.output),
            });
            contexts.push(SpendContext {
                created_at: coin.height,
                coinbase: coin.coinbase,
                spend_height: self.height,
                previous_mtp: self.previous_mtp,
            });
        }

        let mut spent = 0;
        let mut outputs = Vec::with_capacity(tx.outputs.len());
        for output in &tx.outputs {
            spent = add(spent, output.amount)?;
            outputs.push(signing_output(output));
        }
        let fee = available.checked_sub(spent).ok_or(Error::Overspend)?;
        let signing = Signing::new(self.network, &sources, &outputs).map_err(Error::Signing)?;
        for (i, (input, ctx)) in tx.inputs.iter().zip(contexts).enumerate() {
            // Число входов ограничено декодером и размером блока.
            signing
                .verify(i as u32, ctx, &input.proofs)
                .map_err(Error::Signing)?;
        }
        Ok(fee)
    }
}
