//! Experimental regular transfers only. Not accepted by Devnet v1.
//! Кодек проверяет структуру. Права на входы и баланс проверяются отдельно.

use crate::policy::Proof;
use crate::policy_codec::{Condition, MAX_KEYS};
use crate::transfer::OutPoint;
use crate::wire::BLOCK_LIMIT;
use sha2::{Digest, Sha256};

const VERSION: u32 = 2;
const REGULAR: u8 = 0;
const HEADER: usize = 13;
const POINT: usize = 36;
const PROOF: usize = 65;
const MIN_INPUT: usize = POINT + 1 + PROOF;
const MIN_OUTPUT: usize = 8 + 4 + 19 + 32;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Size,
    Version,
    Kind,
    Count,
    Truncated,
    Condition,
    Signer,
    Trailing,
}

pub struct Input {
    pub point: OutPoint,
    pub proofs: Vec<Proof>,
}

pub struct Output {
    pub amount: u64,
    pub condition: Condition,
}

pub struct Transaction {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
}

fn take<const N: usize>(src: &mut &[u8]) -> Result<[u8; N], Error> {
    let (part, rest) = src.split_first_chunk::<N>().ok_or(Error::Truncated)?;
    *src = rest;
    Ok(*part)
}

fn count(src: &mut &[u8], minimum: usize) -> Result<usize, Error> {
    let n = u32::from_be_bytes(take(src)?) as usize;
    if n == 0 || n > src.len() / minimum {
        return Err(Error::Count);
    }
    Ok(n)
}

fn check_proofs(proofs: &[Proof]) -> Result<(), Error> {
    if !(1..=MAX_KEYS).contains(&proofs.len()) {
        return Err(Error::Count);
    }
    let mut next = 0;
    for proof in proofs {
        if proof.index < next || proof.index >= MAX_KEYS {
            return Err(Error::Signer);
        }
        next = proof.index + 1;
    }
    Ok(())
}

impl Transaction {
    /// Decode one complete transfer. No trailing bytes are allowed.
    pub fn decode(mut src: &[u8]) -> Result<Self, Error> {
        if src.len() > BLOCK_LIMIT {
            return Err(Error::Size);
        }
        if u32::from_be_bytes(take(&mut src)?) != VERSION {
            return Err(Error::Version);
        }
        if take::<1>(&mut src)? != [REGULAR] {
            return Err(Error::Kind);
        }
        let n = count(&mut src, MIN_INPUT)?;
        let mut inputs = Vec::with_capacity(n);
        for _ in 0..n {
            let point = OutPoint {
                txid: take(&mut src)?,
                index: u32::from_be_bytes(take(&mut src)?),
            };
            inputs.push(Input {
                point,
                proofs: Vec::new(),
            });
        }
        let m = count(&mut src, MIN_OUTPUT)?;
        // Подписи находятся в конце. Не расходуем их минимальный бюджет на выходы.
        if m * MIN_OUTPUT + n * (1 + PROOF) > src.len() {
            return Err(Error::Count);
        }
        let mut outputs = Vec::with_capacity(m);
        for _ in 0..m {
            let amount = u64::from_be_bytes(take(&mut src)?);
            let len = u32::from_be_bytes(take(&mut src)?) as usize;
            let (bytes, rest) = src.split_at_checked(len).ok_or(Error::Truncated)?;
            let condition = Condition::decode(bytes).map_err(|_| Error::Condition)?;
            outputs.push(Output { amount, condition });
            src = rest;
        }
        for input in &mut inputs {
            let [size] = take(&mut src)?;
            let size = usize::from(size);
            if !(1..=MAX_KEYS).contains(&size) || size > src.len() / PROOF {
                return Err(Error::Count);
            }
            for _ in 0..size {
                let [index] = take(&mut src)?;
                input.proofs.push(Proof {
                    index: usize::from(index),
                    signature: take(&mut src)?,
                });
            }
            check_proofs(&input.proofs)?;
        }
        if !src.is_empty() {
            return Err(Error::Trailing);
        }
        Ok(Self { inputs, outputs })
    }

    /// Experimental ID independent of the chosen signers.
    pub fn txid(&self, network: [u8; 32]) -> Result<[u8; 32], Error> {
        let mut hash = Sha256::new();
        hash.update(b"LOLCOIN/TX-BODY/V2");
        hash.update(network);
        hash.update(self.body()?);
        Ok(hash.finalize().into())
    }

    fn body(&self) -> Result<Vec<u8>, Error> {
        let n = self.inputs.len();
        let m = self.outputs.len();
        if n == 0 || m == 0 {
            return Err(Error::Count);
        }
        if n > BLOCK_LIMIT / MIN_INPUT || m > BLOCK_LIMIT / MIN_OUTPUT {
            return Err(Error::Size);
        }
        // Учитываем минимум одну подпись на вход даже до подписания.
        let mut size = HEADER + n * MIN_INPUT;
        if size + m * MIN_OUTPUT > BLOCK_LIMIT {
            return Err(Error::Size);
        }
        let mut bytes = VERSION.to_be_bytes().to_vec();
        bytes.push(REGULAR);
        bytes.extend((n as u32).to_be_bytes());
        for input in &self.inputs {
            bytes.extend(input.point.txid);
            bytes.extend(input.point.index.to_be_bytes());
        }
        bytes.extend((m as u32).to_be_bytes());
        for output in &self.outputs {
            let condition = output.condition.encode();
            size += 12 + condition.len();
            if size > BLOCK_LIMIT {
                return Err(Error::Size);
            }
            bytes.extend(output.amount.to_be_bytes());
            bytes.extend((condition.len() as u32).to_be_bytes());
            bytes.extend(condition);
        }
        Ok(bytes)
    }

    /// Encode points, outputs and one ordered proof group per input.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut bytes = self.body()?;
        for input in &self.inputs {
            check_proofs(&input.proofs)?;
            if bytes.len() + 1 + PROOF * input.proofs.len() > BLOCK_LIMIT {
                return Err(Error::Size);
            }
            bytes.push(input.proofs.len() as u8);
            for proof in &input.proofs {
                bytes.push(proof.index as u8);
                bytes.extend(proof.signature);
            }
        }
        Ok(bytes)
    }
}
