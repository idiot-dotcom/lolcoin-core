//! Черновая привязка условий к подписи. Не меняет сообщения Devnet v1.

use crate::policy::{Error as PolicyError, Proof, SpendContext};
use crate::policy_codec::Condition;
use crate::transaction::MAX_TRANSACTION_SIZE;
use crate::transfer::OutPoint;
use sha2::{Digest, Sha256};

const BODY: &[u8] = b"LOLCOIN/POLICY-BODY/DRAFT1";
const SIGN: &[u8] = b"LOLCOIN/POLICY-SIGN/DRAFT1";

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    TooLarge,
    InvalidIndex,
    Policy(PolicyError),
}

#[derive(Clone, Copy)]
pub struct Output<'a> {
    pub amount: u64,
    pub condition: &'a Condition,
}

#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub point: OutPoint,
    pub previous: Output<'a>,
}

/// Общий хеш вычисляется один раз. Ссылки на входы остаются неизменными.
pub struct Signing<'a> {
    inputs: &'a [Input<'a>],
    digest: [u8; 32],
}

fn add_output(hash: &mut Sha256, out: Output<'_>, size: &mut u128) -> Result<(), Error> {
    let bytes = out.condition.encode();
    *size += 12 + bytes.len() as u128;
    if *size > MAX_TRANSACTION_SIZE {
        return Err(Error::TooLarge);
    }
    hash.update(out.amount.to_be_bytes());
    hash.update((bytes.len() as u32).to_be_bytes());
    hash.update(bytes);
    Ok(())
}

impl<'a> Signing<'a> {
    /// Предыдущие выходы берутся из доверенного снимка UTXO.
    /// Проверка баланса и повторных трат выполняется отдельно.
    pub fn new(
        network: [u8; 32],
        inputs: &'a [Input<'a>],
        outputs: &[Output<'_>],
    ) -> Result<Self, Error> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err(Error::Empty);
        }
        // Ограничиваем работу до преобразования счётчиков и обхода срезов.
        let minimum = 8 + 99 * inputs.len() as u128 + 63 * outputs.len() as u128;
        if minimum > MAX_TRANSACTION_SIZE {
            return Err(Error::TooLarge);
        }
        let mut size = 8 + 36 * inputs.len() as u128;
        let mut hash = Sha256::new();
        hash.update(BODY);
        hash.update(network);
        hash.update((inputs.len() as u32).to_be_bytes());
        for input in inputs {
            hash.update(input.point.txid);
            hash.update(input.point.index.to_be_bytes());
            add_output(&mut hash, input.previous, &mut size)?;
        }
        hash.update((outputs.len() as u32).to_be_bytes());
        for &output in outputs {
            add_output(&mut hash, output, &mut size)?;
        }
        Ok(Self {
            inputs,
            digest: hash.finalize().into(),
        })
    }

    pub fn message(&self, index: u32) -> Result<Vec<u8>, Error> {
        if index as usize >= self.inputs.len() {
            return Err(Error::InvalidIndex);
        }
        let mut bytes = SIGN.to_vec();
        bytes.extend(self.digest);
        bytes.extend(index.to_be_bytes());
        Ok(bytes)
    }

    pub fn verify(&self, index: u32, ctx: SpendContext, proofs: &[Proof]) -> Result<(), Error> {
        let message = self.message(index)?;
        let previous = self.inputs[index as usize].previous;
        previous
            .condition
            .policy()
            .verify(ctx, &message, proofs)
            .map_err(Error::Policy)
    }
}
