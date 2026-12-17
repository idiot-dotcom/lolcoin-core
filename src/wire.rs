//! Формат Devnet v1 для блоков после Genesis. Проверка заголовков остаётся отдельной.

use crate::transfer::{key, Coin, OutPoint, Output, Transfer, TransferError, Utxos};
use crate::BLOCK_SUBSIDY;
use sha2::{Digest, Sha256};

pub const BLOCK_LIMIT: usize = 1_000_000;
pub const HEADER_SIZE: usize = 84;
const ROOT: &[u8] = b"LOLCOIN/BLOCK-TX-ROOT/V1";
type Hash = [u8; 32];

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Size,
    Truncated,
    Trailing,
    Version,
    Kind,
    Count,
    Condition,
    Coinbase,
    Reward,
    Root,
    Transfer(TransferError),
}

#[derive(Debug)]
pub enum Transaction {
    Regular(Transfer, Vec<[u8; 64]>),
    Coinbase(u64, Vec<Output>),
}

fn take<const N: usize>(src: &mut &[u8]) -> Result<[u8; N], Error> {
    let (part, rest) = src.split_first_chunk::<N>().ok_or(Error::Truncated)?;
    *src = rest;
    Ok(*part)
}

// Проверяем, что даже минимальные элементы помещаются в остаток до выделения памяти.
fn count(src: &mut &[u8], stride: usize) -> Result<usize, Error> {
    let n = u32::from_be_bytes(take(src)?) as usize;
    if n == 0 || n > src.len() / stride {
        return Err(Error::Count);
    }
    Ok(n)
}

fn outputs(src: &mut &[u8]) -> Result<Vec<Output>, Error> {
    let n = count(src, 41)?;
    let mut result = Vec::with_capacity(n);
    for _ in 0..n {
        let amount = u64::from_be_bytes(take(src)?);
        if take::<1>(src)? != [1] {
            return Err(Error::Condition);
        }
        let owner = take(src)?;
        result.push(Output { amount, owner });
    }
    Ok(result)
}

impl Transaction {
    fn read(src: &mut &[u8]) -> Result<Self, Error> {
        let version = u32::from_be_bytes(take(src)?);
        if version != crate::transfer::TRANSFER_VERSION {
            return Err(Error::Version);
        }
        match take::<1>(src)? {
            [1] => {
                let height = u64::from_be_bytes(take(src)?);
                Ok(Self::Coinbase(height, outputs(src)?))
            }
            [0] => {
                let n = count(src, 100)?;
                let mut inputs = Vec::with_capacity(n);
                for _ in 0..n {
                    inputs.push(OutPoint {
                        txid: take(src)?,
                        index: u32::from_be_bytes(take(src)?),
                    });
                }
                let outputs = outputs(src)?;
                let mut signatures = Vec::with_capacity(n);
                for _ in 0..n {
                    signatures.push(take(src)?);
                }
                let transfer = Transfer {
                    version,
                    inputs,
                    outputs,
                };
                Ok(Self::Regular(transfer, signatures))
            }
            _ => Err(Error::Kind),
        }
    }

    /// Только синтаксис. Право расходования проверяет Transfer::apply.
    pub fn decode(mut bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > BLOCK_LIMIT {
            return Err(Error::Size);
        }
        let tx = Self::read(&mut bytes)?;
        if !bytes.is_empty() {
            return Err(Error::Trailing);
        }
        Ok(tx)
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        match self {
            Self::Regular(tx, signatures) => {
                if signatures.len() != tx.inputs.len() {
                    return Err(Error::Count);
                }
                let mut bytes = tx.encode_body().map_err(Error::Transfer)?;
                for signature in signatures {
                    bytes.extend_from_slice(signature);
                }
                Ok(bytes)
            }
            Self::Coinbase(height, outputs) => {
                if outputs.is_empty() || outputs.len() > (BLOCK_LIMIT - 17) / 41 {
                    return Err(Error::Count);
                }
                let mut bytes = crate::transfer::TRANSFER_VERSION.to_be_bytes().to_vec();
                bytes.push(1);
                bytes.extend_from_slice(&height.to_be_bytes());
                bytes.extend_from_slice(&(outputs.len() as u32).to_be_bytes());
                for output in outputs {
                    bytes.extend_from_slice(&output.amount.to_be_bytes());
                    bytes.push(1);
                    bytes.extend_from_slice(&output.owner);
                }
                Ok(bytes)
            }
        }
    }
}

fn digest(domain: &[u8], left: &[u8], right: &[u8]) -> Hash {
    let mut hash = Sha256::new();
    hash.update(domain);
    hash.update(left);
    hash.update(right);
    hash.finalize().into()
}

/// При нечётном числе элементов последний переходит на следующий уровень как есть.
pub fn merkle_root(network: Hash, transactions: &[&[u8]]) -> Result<Hash, Error> {
    let n = u32::try_from(transactions.len()).map_err(|_| Error::Count)?;
    if n == 0 {
        return Ok(digest(ROOT, &n.to_be_bytes(), &[]));
    }
    let mut level: Vec<_> = transactions
        .iter()
        .map(|tx| digest(b"LOLCOIN/BLOCK-TX-LEAF/V1", &network, tx))
        .collect();
    while level.len() > 1 {
        for i in 0..level.len() / 2 {
            let left = &level[2 * i];
            let right = &level[2 * i + 1];
            level[i] = digest(b"LOLCOIN/BLOCK-TX-NODE/V1", left, right);
        }
        let len = level.len();
        if len % 2 == 1 {
            level[len / 2] = level[len - 1];
        }
        level.truncate(len.div_ceil(2));
    }
    Ok(digest(ROOT, &n.to_be_bytes(), &level[0]))
}

/// Проверяет тело относительно переданного корня. Высота и сеть приходят от узла.
/// Заголовок с корнем ещё не подключён к Chain. Genesis здесь запрещён.
pub fn apply_body(
    network: Hash,
    height: u64,
    root: Hash,
    mut bytes: &[u8],
    coins: &mut Utxos,
) -> Result<u128, Error> {
    if bytes.len() > BLOCK_LIMIT - HEADER_SIZE {
        return Err(Error::Size);
    }
    let n = count(&mut bytes, 58)?;
    let mut raw = Vec::with_capacity(n);
    let mut transfers = Vec::new();
    let start = bytes;
    let Transaction::Coinbase(h, reward) = Transaction::read(&mut bytes)? else {
        return Err(Error::Coinbase);
    };
    if height == 0 || h != height {
        return Err(Error::Coinbase);
    }
    raw.push(&start[..start.len() - bytes.len()]);
    for _ in 1..n {
        let start = bytes;
        let Transaction::Regular(tx, signatures) = Transaction::read(&mut bytes)? else {
            return Err(Error::Coinbase);
        };
        raw.push(&start[..start.len() - bytes.len()]);
        transfers.push((tx, signatures));
    }
    if !bytes.is_empty() {
        return Err(Error::Trailing);
    }
    if merkle_root(network, &raw)? != root {
        return Err(Error::Root);
    }

    let txid = crate::authorization::hash_body_commitment(&network, raw[0]);
    let mut working = coins.clone();
    let mut paid = 0u128;
    for (i, output) in reward.into_iter().enumerate() {
        if output.amount == 0 {
            return Err(Error::Reward);
        }
        key(&output.owner).map_err(Error::Transfer)?;
        paid = paid
            .checked_add(u128::from(output.amount))
            .ok_or(Error::Reward)?;
        let point = OutPoint {
            txid,
            index: i as u32,
        };
        let coin = Coin {
            output,
            height,
            coinbase: true,
        };
        if working.insert(point, coin).is_some() {
            return Err(Error::Transfer(TransferError::Collision));
        }
    }
    let mut fees = 0u128;
    for (tx, signatures) in transfers {
        let fee = tx
            .apply(network, height, &signatures, &mut working)
            .map_err(Error::Transfer)?;
        fees = fees.checked_add(fee).ok_or(Error::Reward)?;
    }
    let limit = fees
        .checked_add(u128::from(BLOCK_SUBSIDY))
        .ok_or(Error::Reward)?;
    if paid > limit {
        return Err(Error::Reward);
    }
    *coins = working;
    Ok(fees)
}
