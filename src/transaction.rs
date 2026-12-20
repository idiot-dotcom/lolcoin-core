//! Экспериментальные типы транзакций. Не являются полным валидатором.

use crate::block::HASH_SIZE;
use std::collections::HashSet;

pub const MAX_TRANSACTION_SIZE: u128 = 1_000_000;

pub(crate) fn estimated_wire_size(input_count: usize, output_count: usize) -> u128 {
    13u128 + 100 * input_count as u128 + 41 * output_count as u128
}

/// Ссылка на конкретный выход предыдущей транзакции.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutPoint {
    pub transaction_id: [u8; HASH_SIZE],
    pub output_index: u32,
}

/// Вход ссылается на монеты, которые предполагается потратить.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxInput {
    pub previous_output: OutPoint,
}

/// Сумма выхода в минимальных единицах LOL.
/// Условия расходования будут добавлены до реализации переводов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxOutput {
    pub amount: u64,
}

/// Черновая структура обычной транзакции без сетевого формата.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    pub version: u32,
    pub inputs: Vec<TxInput>,
    pub outputs: Vec<TxOutput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionError {
    UnsupportedVersion,
    EmptyInputs,
    EmptyOutputs,
    DuplicateInput,
    AmountOverflow,
    TooLarge,
}

impl Transaction {
    /// Проверяет только структуру, а не право расходования монет.
    pub fn validate_structure(&self) -> Result<(), TransactionError> {
        if self.version != 1 {
            return Err(TransactionError::UnsupportedVersion);
        }
        if self.inputs.is_empty() {
            return Err(TransactionError::EmptyInputs);
        }
        if self.outputs.is_empty() {
            return Err(TransactionError::EmptyOutputs);
        }

        u32::try_from(self.inputs.len()).map_err(|_| TransactionError::TooLarge)?;
        u32::try_from(self.outputs.len()).map_err(|_| TransactionError::TooLarge)?;
        // Ограничиваем работу до HashSet и проверки авторизации.
        if estimated_wire_size(self.inputs.len(), self.outputs.len()) > MAX_TRANSACTION_SIZE {
            return Err(TransactionError::TooLarge);
        }

        // Один выход нельзя указать дважды в одной транзакции.
        let mut seen = HashSet::new();
        for input in &self.inputs {
            if !seen.insert(input.previous_output) {
                return Err(TransactionError::DuplicateInput);
            }
        }
        self.output_total()?;
        Ok(())
    }

    /// Широкий аккумулятор не ограничивает сумму одним значением u64.
    pub fn output_total(&self) -> Result<u128, TransactionError> {
        self.outputs.iter().try_fold(0u128, |total, output| {
            total
                .checked_add(u128::from(output.amount))
                .ok_or(TransactionError::AmountOverflow)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Transaction {
        Transaction {
            version: 1,
            inputs: vec![TxInput {
                previous_output: OutPoint {
                    transaction_id: [1; HASH_SIZE],
                    output_index: 0,
                },
            }],
            outputs: vec![TxOutput { amount: 50 }],
        }
    }

    #[test]
    fn accepts_valid_structure() {
        assert_eq!(sample().validate_structure(), Ok(()));
    }

    #[test]
    fn rejects_unsupported_version() {
        let mut tx = sample();
        tx.version = 2;
        assert_eq!(
            tx.validate_structure(),
            Err(TransactionError::UnsupportedVersion)
        );
    }

    #[test]
    fn rejects_empty_inputs() {
        let mut tx = sample();
        tx.inputs.clear();
        assert_eq!(tx.validate_structure(), Err(TransactionError::EmptyInputs));
    }

    #[test]
    fn rejects_empty_outputs() {
        let mut tx = sample();
        tx.outputs.clear();
        assert_eq!(tx.validate_structure(), Err(TransactionError::EmptyOutputs));
    }

    #[test]
    fn rejects_oversized_transaction_before_full_validation() {
        let mut tx = sample();
        tx.outputs = vec![TxOutput { amount: 1 }; 25_000];
        assert_eq!(tx.validate_structure(), Err(TransactionError::TooLarge));
    }

    #[test]
    fn rejects_duplicate_input() {
        let mut tx = sample();
        tx.inputs.push(tx.inputs[0].clone());
        assert_eq!(
            tx.validate_structure(),
            Err(TransactionError::DuplicateInput)
        );
    }

    #[test]
    fn sums_outputs_above_u64_maximum() {
        let mut tx = sample();
        tx.outputs = vec![TxOutput { amount: u64::MAX }, TxOutput { amount: 1 }];
        assert_eq!(tx.output_total(), Ok(u128::from(u64::MAX) + 1));
    }
}
