//! Черновой формат подписи Devnet. Не является валидатором UTXO.

use crate::signature::verify_signature;
use crate::transaction::{Transaction, TransactionError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizationError {
    Structure(TransactionError),
    InvalidInputIndex,
    InvalidOutputKeys,
    TooManyElements,
    InvalidSignature,
}

/// Условие расходования и сумма из доверенного UTXO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SigningOutput {
    pub amount: u64,
    pub public_key: [u8; 32],
}

/// Ключи выходов передаются отдельно до изменения модели Transaction.
/// Вызывающий код обязан связать их с фактическими выходами.
pub fn signing_message(
    tx: &Transaction,
    network: &[u8; 32],
    output_keys: &[[u8; 32]],
    input_index: u32,
    previous: &SigningOutput,
) -> Result<Vec<u8>, AuthorizationError> {
    tx.validate_structure()
        .map_err(AuthorizationError::Structure)?;
    if input_index as usize >= tx.inputs.len() {
        return Err(AuthorizationError::InvalidInputIndex);
    }
    if output_keys.len() != tx.outputs.len() {
        return Err(AuthorizationError::InvalidOutputKeys);
    }
    let inputs =
        u32::try_from(tx.inputs.len()).map_err(|_| AuthorizationError::TooManyElements)?;
    let outputs =
        u32::try_from(tx.outputs.len()).map_err(|_| AuthorizationError::TooManyElements)?;

    // Фиксированные размеры и счётчики исключают неоднозначное кодирование.
    let mut message = b"LOLCOIN/TX-SIGN/V1".to_vec();
    message.extend_from_slice(network);
    message.extend_from_slice(&tx.version.to_be_bytes());
    message.extend_from_slice(&inputs.to_be_bytes());
    for input in &tx.inputs {
        message.extend_from_slice(&input.previous_output.transaction_id);
        message.extend_from_slice(&input.previous_output.output_index.to_be_bytes());
    }
    message.extend_from_slice(&outputs.to_be_bytes());
    for (output, key) in tx.outputs.iter().zip(output_keys) {
        message.extend_from_slice(&output.amount.to_be_bytes());
        message.push(1);
        message.extend_from_slice(key);
    }
    message.extend_from_slice(&input_index.to_be_bytes());
    message.extend_from_slice(&previous.amount.to_be_bytes());
    message.push(1);
    message.extend_from_slice(&previous.public_key);
    Ok(message)
}

/// Проверяет один вход, но не наличие UTXO и не баланс транзакции.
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
                    output_index: 0,
                },
            }],
            outputs: vec![TxOutput { amount: 40 }],
        }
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
