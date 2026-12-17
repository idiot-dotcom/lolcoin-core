//! Экспериментальные переводы devnet. Не входят в правила заголовков v1.
//! Состояние и высоту предоставляет вызывающий код из проверенной истории.

use crate::authorization::{hash_body_commitment, signature_message_for_commitment, SigningOutput};
use crate::transaction::{estimated_wire_size, MAX_TRANSACTION_SIZE};
use crate::COINBASE_MATURITY;
use ed25519_dalek::{Signature, VerifyingKey};
use std::collections::{BTreeMap, BTreeSet};

pub const TRANSFER_VERSION: u32 = 1;
const ED25519_CONDITION: u8 = 1;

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
    pub version: u32,
    pub inputs: Vec<OutPoint>,
    pub outputs: Vec<Output>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum TransferError {
    Empty,
    TooLarge,
    InvalidVersion,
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

pub(crate) fn key(bytes: &[u8; 32]) -> Result<VerifyingKey, TransferError> {
    let key = VerifyingKey::from_bytes(bytes).map_err(|_| TransferError::InvalidKey)?;
    if key.is_weak() {
        return Err(TransferError::InvalidKey);
    }
    Ok(key)
}

impl Transfer {
    fn check_size(&self) -> Result<(), TransferError> {
        if self.version != TRANSFER_VERSION {
            return Err(TransferError::InvalidVersion);
        }
        if self.inputs.is_empty() || self.outputs.is_empty() {
            return Err(TransferError::Empty);
        }
        let input_count = u32::try_from(self.inputs.len()).map_err(|_| TransferError::TooLarge)?;
        let output_count =
            u32::try_from(self.outputs.len()).map_err(|_| TransferError::TooLarge)?;
        let _ = (input_count, output_count);
        // 13 байт заголовка, 100 на вход с подписью, 41 на выход с типом условия.
        if estimated_wire_size(self.inputs.len(), self.outputs.len()) > MAX_TRANSACTION_SIZE {
            return Err(TransferError::TooLarge);
        }
        Ok(())
    }

    /// Каноническое тело транзакции: version, kind, inputs, outputs (big-endian).
    /// Подписи не включаются. Текущая версия поддерживает один тип условия Ed25519.
    pub fn encode_body(&self) -> Result<Vec<u8>, TransferError> {
        self.check_size()?;
        let mut body = Vec::with_capacity(13 + 36 * self.inputs.len() + 41 * self.outputs.len());
        body.extend_from_slice(&self.version.to_be_bytes());
        body.push(0);
        body.extend_from_slice(&(self.inputs.len() as u32).to_be_bytes());
        for input in &self.inputs {
            body.extend_from_slice(&input.txid);
            body.extend_from_slice(&input.index.to_be_bytes());
        }
        body.extend_from_slice(&(self.outputs.len() as u32).to_be_bytes());
        for output in &self.outputs {
            body.extend_from_slice(&output.amount.to_be_bytes());
            body.push(ED25519_CONDITION);
            body.extend_from_slice(&output.owner);
        }
        Ok(body)
    }

    /// Идентификатор тела привязан к сети. Подписи не входят в идентификатор.
    pub fn txid(&self, network_id: [u8; 32]) -> Result<[u8; 32], TransferError> {
        let body = self.encode_body()?;
        Ok(hash_body_commitment(&network_id, &body))
    }

    /// Короткое сообщение конкретного входа: общий commitment плюс данные UTXO.
    pub fn signature_message(
        &self,
        network_id: [u8; 32],
        input_index: u32,
        coin: &Coin,
    ) -> Result<Vec<u8>, TransferError> {
        if usize::try_from(input_index).map_err(|_| TransferError::TooLarge)? >= self.inputs.len() {
            return Err(TransferError::InvalidSignature);
        }
        let commitment = self.txid(network_id)?;
        Ok(self.signature_message_with_commitment(network_id, input_index, coin, commitment))
    }

    fn signature_message_with_commitment(
        &self,
        network_id: [u8; 32],
        input_index: u32,
        coin: &Coin,
        commitment: [u8; 32],
    ) -> Vec<u8> {
        signature_message_for_commitment(
            &network_id,
            &commitment,
            input_index,
            &SigningOutput {
                amount: coin.output.amount,
                public_key: coin.output.owner,
            },
        )
    }

    /// Общая проверка для очереди и блока без изменения UTXO.
    pub(crate) fn validate(
        &self,
        network_id: [u8; 32],
        height: u64,
        signatures: &[[u8; 64]],
        coins: &Utxos,
    ) -> Result<([u8; 32], u128), TransferError> {
        use TransferError::*;

        let txid = self.txid(network_id)?;
        if signatures.len() != self.inputs.len() {
            return Err(InvalidSignature);
        }
        let mut seen = BTreeSet::new();
        let mut available = 0u128;
        for input in &self.inputs {
            if !seen.insert(input) {
                return Err(Duplicate);
            }
            let coin = coins.get(input).ok_or(Missing)?;
            let depth = height.checked_sub(coin.height).ok_or(Immature)?;
            if coin.coinbase && depth < COINBASE_MATURITY {
                return Err(Immature);
            }
            available = available
                .checked_add(u128::from(coin.output.amount))
                .ok_or(Overflow)?;
        }
        let mut spent = 0u128;
        for (i, output) in self.outputs.iter().enumerate() {
            if output.amount == 0 {
                return Err(InvalidAmount);
            }
            key(&output.owner)?;
            spent = spent
                .checked_add(u128::from(output.amount))
                .ok_or(Overflow)?;
            let index = u32::try_from(i).map_err(|_| TooLarge)?;
            if coins.contains_key(&OutPoint { txid, index }) {
                return Err(Collision);
            }
        }
        let fee = available.checked_sub(spent).ok_or(Overspend)?;
        for (index, (input, bytes)) in self.inputs.iter().zip(signatures).enumerate() {
            let coin = coins.get(input).ok_or(Missing)?;
            let owner = key(&coin.output.owner)?;
            let input_index = u32::try_from(index).map_err(|_| TooLarge)?;
            let message =
                self.signature_message_with_commitment(network_id, input_index, coin, txid);
            let signature = Signature::from_bytes(bytes);
            owner
                .verify_strict(&message, &signature)
                .map_err(|_| InvalidSignature)?;
        }
        Ok((txid, fee))
    }

    /// Сначала проверяем весь перевод. При ошибке ни одна монета не списана.
    /// Разница входов и выходов возвращается как комиссия в минимальных единицах.
    pub fn apply(
        &self,
        network_id: [u8; 32],
        height: u64,
        signatures: &[[u8; 64]],
        coins: &mut Utxos,
    ) -> Result<u128, TransferError> {
        let (txid, fee) = self.validate(network_id, height, signatures, coins)?;
        for input in &self.inputs {
            coins.remove(input);
        }
        for (i, &output) in self.outputs.iter().enumerate() {
            let index = u32::try_from(i).map_err(|_| TransferError::TooLarge)?;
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

/// Один уже декодированный и подписанный перевод в экспериментальном пакете.
#[derive(Debug, Clone, Copy)]
pub struct SignedTransferRef<'a> {
    pub transfer: &'a Transfer,
    pub signatures: &'a [[u8; 64]],
}

/// Атомарно применяет упорядоченные обычные переводы к UTXO-снимку.
///
/// Это вспомогательная проверка перехода состояния, а не полный валидатор блока:
/// формат wire, coinbase, subsidy и Merkle commitment здесь не проверяются.
pub fn apply_transfer_batch(
    network_id: [u8; 32],
    height: u64,
    transfers: &[SignedTransferRef<'_>],
    coins: &mut Utxos,
) -> Result<u128, TransferError> {
    if transfers.is_empty() {
        return Ok(0);
    }

    let mut working = coins.clone();
    let mut total_fees = 0u128;
    for signed in transfers {
        let fee = signed
            .transfer
            .apply(network_id, height, signed.signatures, &mut working)?;
        total_fees = total_fees.checked_add(fee).ok_or(TransferError::Overflow)?;
    }

    *coins = working;
    Ok(total_fees)
}
