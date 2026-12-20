//! Черновой формат подписи Devnet. Не является валидатором UTXO.

use crate::signature::verify_signature;
use crate::transaction::{
    estimated_wire_size, Transaction, TransactionError, MAX_TRANSACTION_SIZE,
};
use sha2::{Digest, Sha256};

const BODY_DOMAIN: &[u8] = b"LOLCOIN/TX-BODY/V1";
const SIGN_DOMAIN: &[u8] = b"LOLCOIN/TX-SIGN/V1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizationError {
    Structure(TransactionError),
    InvalidInputIndex,
    InvalidOutputKeys,
    TooManyElements,
    TooLarge,
    InvalidSignature,
}

/// Условие расходования и сумма из доверенного UTXO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SigningOutput {
    pub amount: u64,
    pub public_key: [u8; 32],
}

/// Строит каноническое тело v1. Ключи выходов должны соответствовать TxOutput.
pub fn canonical_body(
    tx: &Transaction,
    output_keys: &[[u8; 32]],
) -> Result<Vec<u8>, AuthorizationError> {
    let input_count =
        u32::try_from(tx.inputs.len()).map_err(|_| AuthorizationError::TooManyElements)?;
    let output_count =
        u32::try_from(tx.outputs.len()).map_err(|_| AuthorizationError::TooManyElements)?;
    if output_keys.len() != tx.outputs.len() {
        return Err(AuthorizationError::InvalidOutputKeys);
    }

    // Проверяем лимит до обхода входов и создания HashSet в validate_structure.
    if estimated_wire_size(tx.inputs.len(), tx.outputs.len()) > MAX_TRANSACTION_SIZE {
        return Err(AuthorizationError::TooLarge);
    }
    tx.validate_structure()
        .map_err(AuthorizationError::Structure)?;

    let mut body = Vec::with_capacity(13 + 36 * tx.inputs.len() + 41 * tx.outputs.len());
    body.extend_from_slice(&tx.version.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&input_count.to_be_bytes());
    for input in &tx.inputs {
        body.extend_from_slice(&input.previous_output.transaction_id);
        body.extend_from_slice(&input.previous_output.output_index.to_be_bytes());
    }
    body.extend_from_slice(&output_count.to_be_bytes());
    for (output, key) in tx.outputs.iter().zip(output_keys) {
        body.extend_from_slice(&output.amount.to_be_bytes());
        body.push(1);
        body.extend_from_slice(key);
    }
    Ok(body)
}

/// Вычисляет сетевой commitment тела; подписи в него не входят.
pub(crate) fn hash_body_commitment(network: &[u8; 32], body: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(BODY_DOMAIN);
    hash.update(network);
    hash.update(body);
    hash.finalize().into()
}

pub(crate) fn signature_message_for_commitment(
    network: &[u8; 32],
    commitment: &[u8; 32],
    input_index: u32,
    previous: &SigningOutput,
) -> Vec<u8> {
    let mut message = Vec::with_capacity(SIGN_DOMAIN.len() + 32 + 32 + 4 + 8 + 1 + 32);
    message.extend_from_slice(SIGN_DOMAIN);
    message.extend_from_slice(network);
    message.extend_from_slice(commitment);
    message.extend_from_slice(&input_index.to_be_bytes());
    message.extend_from_slice(&previous.amount.to_be_bytes());
    message.push(1);
    message.extend_from_slice(&previous.public_key);
    message
}

/// Строит короткое подписываемое сообщение: общий commitment и контекст UTXO.
pub fn signing_message(
    tx: &Transaction,
    network: &[u8; 32],
    output_keys: &[[u8; 32]],
    input_index: u32,
    previous: &SigningOutput,
) -> Result<Vec<u8>, AuthorizationError> {
    if usize::try_from(input_index).map_err(|_| AuthorizationError::InvalidInputIndex)?
        >= tx.inputs.len()
    {
        return Err(AuthorizationError::InvalidInputIndex);
    }
    let body = canonical_body(tx, output_keys)?;
    let commitment = hash_body_commitment(network, &body);
    Ok(signature_message_for_commitment(
        network,
        &commitment,
        input_index,
        previous,
    ))
}

/// Проверяет одну подпись; наличие и баланс UTXO проверяются отдельно.
pub fn verify_input(
    tx: &Transaction,
    network: &[u8; 32],
    output_keys: &[[u8; 32]],
    input_index: u32,
    previous: &SigningOutput,
    signature: &[u8; 64],
) -> Result<(), AuthorizationError> {
    let message = signing_message(tx, network, output_keys, input_index, previous)?;
    if !verify_signature(&previous.public_key, &message, signature) {
        return Err(AuthorizationError::InvalidSignature);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transaction::{OutPoint, TxInput, TxOutput};
    use ed25519_dalek::{Signer, SigningKey};

    fn sample() -> Transaction {
        Transaction {
            version: 1,
            inputs: vec![TxInput {
                previous_output: OutPoint {
                    transaction_id: [1; 32],
                    output_index: 2,
                },
            }],
            outputs: vec![TxOutput { amount: 5 }],
        }
    }

    #[test]
    fn canonical_body_matches_big_endian_vector() {
        let expected = [
            vec![0, 0, 0, 1, 0, 0, 0, 0, 1],
            vec![1; 32],
            vec![0, 0, 0, 2, 0, 0, 0, 1],
            vec![0, 0, 0, 0, 0, 0, 0, 5, 1],
            vec![4; 32],
        ]
        .concat();
        let body = canonical_body(&sample(), &[[4; 32]]).unwrap();
        assert_eq!(body, expected);
        assert_eq!(body.len(), 90);
    }

    #[test]
    fn signature_binds_network_amount_and_recipient() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let previous = SigningOutput {
            amount: 50,
            public_key: key.verifying_key().to_bytes(),
        };
        let mut tx = sample();
        let network = [2; 32];
        let recipients = [[3; 32]];
        let message = signing_message(&tx, &network, &recipients, 0, &previous).unwrap();
        let signature = key.sign(&message).to_bytes();
        assert_eq!(
            verify_input(&tx, &network, &recipients, 0, &previous, &signature),
            Ok(())
        );
        assert_eq!(
            verify_input(&tx, &[4; 32], &recipients, 0, &previous, &signature),
            Err(AuthorizationError::InvalidSignature)
        );
        assert_eq!(
            verify_input(&tx, &network, &[[4; 32]], 0, &previous, &signature),
            Err(AuthorizationError::InvalidSignature)
        );
        tx.outputs[0].amount += 1;
        assert_eq!(
            verify_input(&tx, &network, &recipients, 0, &previous, &signature),
            Err(AuthorizationError::InvalidSignature)
        );
    }

    #[test]
    fn each_input_gets_a_distinct_signature_message() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let previous = SigningOutput {
            amount: 50,
            public_key: key.verifying_key().to_bytes(),
        };
        let mut tx = sample();
        tx.inputs.push(TxInput {
            previous_output: OutPoint {
                transaction_id: [2; 32],
                output_index: 0,
            },
        });
        let recipients = [[4; 32]];
        let first = signing_message(&tx, &[2; 32], &recipients, 0, &previous).unwrap();
        let second = signing_message(&tx, &[2; 32], &recipients, 1, &previous).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn signing_message_matches_independent_field_vector() {
        let previous = SigningOutput {
            amount: 0x0102_0304_0506_0708,
            public_key: [4; 32],
        };
        let message = signature_message_for_commitment(&[2; 32], &[3; 32], 0x090a_0b0c, &previous);
        let mut expected = b"LOLCOIN/TX-SIGN/V1".to_vec();
        expected.extend_from_slice(&[2; 32]);
        expected.extend_from_slice(&[3; 32]);
        expected.extend_from_slice(&[9, 10, 11, 12]);
        expected.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        expected.push(1);
        expected.extend_from_slice(&[4; 32]);

        assert_eq!(message, expected);
        assert_eq!(message.len(), 127);
    }

    #[test]
    fn rejects_invalid_index_and_key_count() {
        let tx = sample();
        let previous = SigningOutput {
            amount: 50,
            public_key: [7; 32],
        };
        assert_eq!(
            signing_message(&tx, &[2; 32], &[[3; 32]], 1, &previous),
            Err(AuthorizationError::InvalidInputIndex)
        );
        assert_eq!(
            signing_message(&tx, &[2; 32], &[], 0, &previous),
            Err(AuthorizationError::InvalidOutputKeys)
        );
    }
}
