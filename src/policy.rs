//! Экспериментальные условия расходования. Не подключены к консенсусу v1.

use crate::transfer::key;
use crate::COINBASE_MATURITY;
use ed25519_dalek::Signature;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Threshold,
    InvalidKey,
    KeyOrder,
    SignatureCount,
    SignerOrder,
    UnknownSigner,
    InvalidSignature,
    Immature,
    HeightLocked,
    TimeLocked,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Locks {
    pub min_height: Option<u64>,
    pub min_mtp: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpendContext {
    pub created_at: u64,
    pub coinbase: bool,
    pub spend_height: u64,
    pub previous_mtp: u64,
}

impl Locks {
    /// Обе границы включительны. Время берётся из предыдущей цепочки.
    pub fn check(&self, context: SpendContext) -> Result<(), Error> {
        let depth = context
            .spend_height
            .checked_sub(context.created_at)
            .ok_or(Error::Immature)?;
        if context.coinbase && depth < COINBASE_MATURITY {
            return Err(Error::Immature);
        }
        if self.min_height.is_some_and(|h| context.spend_height < h) {
            return Err(Error::HeightLocked);
        }
        if self.min_mtp.is_some_and(|t| context.previous_mtp < t) {
            return Err(Error::TimeLocked);
        }
        Ok(())
    }
}

pub struct Proof {
    pub index: usize,
    pub signature: [u8; 64],
}

pub struct Policy<'a> {
    pub keys: &'a [[u8; 32]],
    pub threshold: usize,
    pub locks: Locks,
}

impl Policy<'_> {
    /// Проверяет условия для готового сообщения. Привязку сообщения к сети,
    /// транзакции, входу и условиям выхода должен обеспечить вызывающий код.
    pub fn verify(
        &self,
        context: SpendContext,
        message: &[u8],
        proofs: &[Proof],
    ) -> Result<(), Error> {
        if self.threshold == 0 || self.threshold > self.keys.len() {
            return Err(Error::Threshold);
        }
        if proofs.len() != self.threshold {
            return Err(Error::SignatureCount);
        }
        self.locks.check(context)?;

        // Строгий порядок исключает повтор ключа или индекса.
        if self.keys.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(Error::KeyOrder);
        }
        if proofs.windows(2).any(|pair| pair[0].index >= pair[1].index) {
            return Err(Error::SignerOrder);
        }
        if proofs.iter().any(|proof| proof.index >= self.keys.len()) {
            return Err(Error::UnknownSigner);
        }

        // Проверяем даже ключи, не участвующие в конкретной трате.
        let mut pending = proofs.iter().peekable();
        for (index, bytes) in self.keys.iter().enumerate() {
            let signer = key(bytes).map_err(|_| Error::InvalidKey)?;
            if let Some(proof) = pending.next_if(|proof| proof.index == index) {
                let signature = Signature::from_bytes(&proof.signature);
                signer
                    .verify_strict(message, &signature)
                    .map_err(|_| Error::InvalidSignature)?;
            }
        }
        Ok(())
    }
}
