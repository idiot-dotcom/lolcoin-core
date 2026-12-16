//! Экспериментальные переводы devnet. Не входят в правила заголовков v1.
//! Состояние и высоту предоставляет вызывающий код из проверенной истории.

use crate::COINBASE_MATURITY;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const TRANSFER_VERSION: u32 = 1;
const ED25519_CONDITION: u8 = 1;
const MAX_TRANSFER_SIZE: u128 = 1_000_000;
const BODY_DOMAIN: &[u8] = b"LOLCOIN/TX-BODY/V1";
const SIGN_DOMAIN: &[u8] = b"LOLCOIN/TX-SIGN/V1";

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

fn key(bytes: &[u8; 32]) -> Result<VerifyingKey, TransferError> {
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
        // 12 байт заголовка, 100 на вход с подписью, 41 на выход с типом условия.
        let size = 12u128 + 100 * self.inputs.len() as u128 + 41 * self.outputs.len() as u128;
        if size > MAX_TRANSFER_SIZE {
            return Err(TransferError::TooLarge);
        }
        Ok(())
    }

    /// Каноническое тело транзакции: version, inputs, outputs (big-endian).
    /// Подписи не включаются. Текущая версия поддерживает один тип условия Ed25519.
    pub fn encode_body(&self) -> Result<Vec<u8>, TransferError> {
        self.check_size()?;
        let mut body = Vec::with_capacity(
            12 + 36 * self.inputs.len() + 41 * self.outputs.len(),
        );
        body.extend_from_slice(&self.version.to_be_bytes());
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
        let mut hash = Sha256::new();
        hash.update(BODY_DOMAIN);
        hash.update(network_id);
        hash.update(body);
        Ok(hash.finalize().into())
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
        let mut message = Vec::with_capacity(SIGN_DOMAIN.len() + 32 + 32 + 4 + 8 + 1 + 32);
        message.extend_from_slice(SIGN_DOMAIN);
        message.extend_from_slice(&network_id);
        message.extend_from_slice(&commitment);
        message.extend_from_slice(&input_index.to_be_bytes());
        message.extend_from_slice(&coin.output.amount.to_be_bytes());
        message.push(ED25519_CONDITION);
        message.extend_from_slice(&coin.output.owner);
        message
    }

    /// Сначала проверяем весь перевод. При ошибке ни одна монета не списана.
    /// Разница входов и выходов возвращается как комиссия в минимальных единицах.
    pub fn apply(
        &self,
        network_id: [u8; 32],
        height: u64,
        signatures: &[[u8; 64]],
        coins: &mut Utxos,
    ) -> Result<u64, TransferError> {
        use TransferError::*;

        let txid = self.txid(network_id)?;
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
        for input in &self.inputs {
            coins.remove(input);
        }
        for (i, &output) in self.outputs.iter().enumerate() {
            let index = u32::try_from(i).map_err(|_| TooLarge)?;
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
