//! Проверка баланса UTXO без авторизации и расходования монет.

use crate::transaction::{OutPoint, Transaction, TransactionError, TxOutput};
use crate::COINBASE_MATURITY;
use std::collections::HashMap;

/// Неизрасходованный выход и сведения о его создании.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UtxoEntry {
    pub output: TxOutput,
    pub created_height: u64,
    pub is_coinbase: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UtxoError {
    Structure(TransactionError),
    MissingOutput,
    FutureOutput,
    ImmatureCoinbase,
    InsufficientFunds,
    AmountOverflow,
}

/// Проверяет только наличие и суммы выходов, но не подписи.
/// Возвращает потенциальную комиссию. Состояние не изменяется.
/// Карта должна поступать из доверенного состояния цепочки.
pub fn check_balance(
    tx: &Transaction,
    unspent: &HashMap<OutPoint, UtxoEntry>,
    spending_height: u64,
) -> Result<u128, UtxoError> {
    tx.validate_structure().map_err(UtxoError::Structure)?;
    let mut input_total = 0u128;
    for input in &tx.inputs {
        let entry = unspent
            .get(&input.previous_output)
            .ok_or(UtxoError::MissingOutput)?;
        let age = spending_height
            .checked_sub(entry.created_height)
            .ok_or(UtxoError::FutureOutput)?;
        if entry.is_coinbase && age < COINBASE_MATURITY {
            return Err(UtxoError::ImmatureCoinbase);
        }
        input_total = input_total
            .checked_add(u128::from(entry.output.amount))
            .ok_or(UtxoError::AmountOverflow)?;
    }
    let output_total = tx.output_total().map_err(UtxoError::Structure)?;
    input_total
        .checked_sub(output_total)
        .ok_or(UtxoError::InsufficientFunds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transaction::TxInput;

    fn fixture() -> (Transaction, HashMap<OutPoint, UtxoEntry>) {
        let point = OutPoint {
            transaction_id: [1; 32],
            output_index: 0,
        };
        let tx = Transaction {
            version: 1,
            inputs: vec![TxInput {
                previous_output: point,
            }],
            outputs: vec![TxOutput { amount: 40 }],
        };
        let entries = HashMap::from([(
            point,
            UtxoEntry {
                output: TxOutput { amount: 50 },
                created_height: 10,
                is_coinbase: true,
            },
        )]);
        (tx, entries)
    }

    #[test]
    fn calculates_fee_without_mutation() {
        let (tx, entries) = fixture();
        let before = entries.clone();
        assert_eq!(check_balance(&tx, &entries, 110), Ok(10));
        assert_eq!(entries, before);
    }

    #[test]
    fn rejects_missing_output() {
        let (tx, _) = fixture();
        assert_eq!(
            check_balance(&tx, &HashMap::new(), 110),
            Err(UtxoError::MissingOutput)
        );
    }

    #[test]
    fn rejects_immature_coinbase() {
        let (tx, entries) = fixture();
        assert_eq!(
            check_balance(&tx, &entries, 109),
            Err(UtxoError::ImmatureCoinbase)
        );
    }

    #[test]
    fn rejects_future_output() {
        let (tx, entries) = fixture();
        assert_eq!(
            check_balance(&tx, &entries, 9),
            Err(UtxoError::FutureOutput)
        );
    }

    #[test]
    fn rejects_insufficient_funds() {
        let (mut tx, entries) = fixture();
        tx.outputs[0].amount = 51;
        assert_eq!(
            check_balance(&tx, &entries, 110),
            Err(UtxoError::InsufficientFunds)
        );
    }

    #[test]
    fn rejects_duplicate_input() {
        let (mut tx, entries) = fixture();
        tx.inputs.push(tx.inputs[0].clone());
        assert_eq!(
            check_balance(&tx, &entries, 110),
            Err(UtxoError::Structure(TransactionError::DuplicateInput))
        );
    }
}


    #[test]
    fn sums_multiple_inputs_above_u64_maximum() {
        let first = OutPoint {
            transaction_id: [1; 32],
            output_index: 0,
        };
        let second = OutPoint {
            transaction_id: [2; 32],
            output_index: 0,
        };
        let tx = Transaction {
            version: 1,
            inputs: vec![
                TxInput {
                    previous_output: first,
                },
                TxInput {
                    previous_output: second,
                },
            ],
            outputs: vec![TxOutput { amount: u64::MAX }],
        };
        let entry = || UtxoEntry {
            output: TxOutput { amount: u64::MAX },
            created_height: 0,
            is_coinbase: false,
        };
        let entries = HashMap::from([(first, entry()), (second, entry())]);

        assert_eq!(
            check_balance(&tx, &entries, 0),
            Ok(u128::from(u64::MAX))
        );
    }
