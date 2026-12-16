//! Экспериментальные переводы devnet. Не входят в правила заголовков v1.
//! Состояние и высоту предоставляет вызывающий код из проверенной истории.

use crate::COINBASE_MATURITY;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct OutPoint {
    pub txid: [u8; 32],
    pub index: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Output {
    pub owner: [u8; 32],
    pub amount: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Coin {
    pub output: Output,
    pub height: u64,
    pub coinbase: bool,
}

pub type Utxos = BTreeMap<OutPoint, Coin>;

#[derive(Debug, Clone)]
pub struct Transfer {
    pub inputs: Vec<OutPoint>,
    pub outputs: Vec<Output>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum TransferError {
    Empty,
    TooLarge,
    Duplicate,
    Missing,
    Immature,
    InvalidKey,
    InvalidSignature,
    InvalidAmount,
    Overflow,
    Overspend,
    Collision,
}

fn key(bytes: &[u8; 32]) -> Result<VerifyingKey, TransferError> {
    let key = VerifyingKey::from_bytes(bytes).map_err(|_| TransferError::InvalidKey)?;
    if key.is_weak() {
        return Err(TransferError::InvalidKey);
    }
    Ok(key)
}

impl Transfer {
    /// Временный формат для экспериментов. Подпись привязана к genesis сети,
    /// порядку входов, суммам и всем получателям, включая сдачу.
    pub fn digest(&self, genesis: [u8; 32]) -> Result<[u8; 32], TransferError> {
        if self.inputs.is_empty() || self.outputs.is_empty() {
            return Err(TransferError::Empty);
        }
        // Верхняя граница работы до проверки подписей. Вход включает 64 байта подписи.
        let size = 8 + 100 * self.inputs.len() as u128 + 40 * self.outputs.len() as u128;
        if size > 1_000_000 {
            return Err(TransferError::TooLarge);
        }
        let mut hash = Sha256::new();
        hash.update(b"LOLCOIN/devnet/transfer/v0");
        hash.update(genesis);
        hash.update((self.inputs.len() as u32).to_be_bytes());
        for input in &self.inputs {
            hash.update(input.txid);
            hash.update(input.index.to_be_bytes());
        }
        hash.update((self.outputs.len() as u32).to_be_bytes());
        for output in &self.outputs {
            hash.update(output.owner);
            hash.update(output.amount.to_be_bytes());
        }
        Ok(hash.finalize().into())
    }

    /// Сначала проверяем весь перевод. При ошибке ни одна монета не списана.
    /// Разница входов и выходов возвращается как комиссия в минимальных единицах.
    pub fn apply(
        &self,
        genesis: [u8; 32],
        height: u64,
        signatures: &[[u8; 64]],
        coins: &mut Utxos,
    ) -> Result<u64, TransferError> {
        use TransferError::*;

        let txid = self.digest(genesis)?;
        if signatures.len() != self.inputs.len() {
            return Err(InvalidSignature);
        }
        let mut seen = BTreeSet::new();
        let mut available = 0u64;
        for input in &self.inputs {
            if !seen.insert(input) {
                return Err(Duplicate);
            }
            let coin = coins.get(input).ok_or(Missing)?;
            let depth = height.checked_sub(coin.height).ok_or(Immature)?;
            if coin.coinbase && depth < COINBASE_MATURITY {
                return Err(Immature);
            }
            available = available.checked_add(coin.output.amount).ok_or(Overflow)?;
        }
        let mut spent = 0u64;
        for (i, output) in self.outputs.iter().enumerate() {
            if output.amount == 0 {
                return Err(InvalidAmount);
            }
            key(&output.owner)?;
            spent = spent.checked_add(output.amount).ok_or(Overflow)?;
            let index = i as u32;
            if coins.contains_key(&OutPoint { txid, index }) {
                return Err(Collision);
            }
        }
        let fee = available.checked_sub(spent).ok_or(Overspend)?;
        for (input, bytes) in self.inputs.iter().zip(signatures) {
            let owner = key(&coins[input].output.owner)?;
            let signature = Signature::from_bytes(bytes);
            owner
                .verify_strict(&txid, &signature)
                .map_err(|_| InvalidSignature)?;
        }
        for input in &self.inputs {
            coins.remove(input);
        }
        for (i, &output) in self.outputs.iter().enumerate() {
            let index = i as u32;
            let point = OutPoint { txid, index };
            let coin = Coin {
                output,
                height,
                coinbase: false,
            };
            coins.insert(point, coin);
        }
        Ok(fee)
    }
}
