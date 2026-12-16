//! Целочисленный ASERT / Integer ASERT target calculation.
//! Экспериментальная привязка к времени и высоте genesis.

use crate::TARGET_BLOCK_SECONDS;
use num_bigint::BigUint;

/// Отставание от графика на час приблизительно удваивает target.
pub const HALF_LIFE_SECONDS: i128 = 3_600;
const FRACTION_SCALE: i128 = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifficultyError {
    InvalidTarget,
    InvalidHeight,
}

/// Рассчитывает target следующего блока по времени его родителя.
/// Calculate the next target using the parent and a fixed anchor.
///
/// Anchor target относится к первому блоку после anchor.
/// При идеальном графике target остаётся неизменным.
/// Все target представлены 32 байтами в порядке big-endian.
pub fn next_target(
    anchor_target: [u8; 32],
    pow_limit: [u8; 32],
    anchor_height: u64,
    anchor_time: u64,
    parent_height: u64,
    parent_time: u64,
) -> Result<[u8; 32], DifficultyError> {
    let anchor = BigUint::from_bytes_be(&anchor_target);
    let limit = BigUint::from_bytes_be(&pow_limit);
    let one = BigUint::from(1u8);
    if anchor < one || anchor > limit {
        return Err(DifficultyError::InvalidTarget);
    }

    let height_delta = parent_height
        .checked_sub(anchor_height)
        .ok_or(DifficultyError::InvalidHeight)?;
    // Знаковая арифметика нужна для отрицательного отклонения времени.
    let elapsed = i128::from(parent_time) - i128::from(anchor_time);
    let expected = i128::from(height_delta) * i128::from(TARGET_BLOCK_SECONDS);
    let exponent = (elapsed - expected) * FRACTION_SCALE / HALF_LIFE_SECONDS;

    // Целая часть задаёт степень двойки; дробная лежит в [0, 65535].
    let shifts = exponent.div_euclid(FRACTION_SCALE);
    let fraction = exponent.rem_euclid(FRACTION_SCALE) as u128;

    // Полиномиальное приближение 2^fraction из семейства ASERTI3-2d.
    // Целочисленное округление исключает различия между платформами.
    let factor = 65_536u128
        + ((195_766_423_245_049u128 * fraction
            + 971_821_376u128 * fraction * fraction
            + 5_127u128 * fraction * fraction * fraction
            + (1u128 << 47))
            >> 48);

    // Ограничиваем сдвиги заранее, чтобы не выделять огромную память.
    let target = if shifts >= 256 {
        limit.clone()
    } else if shifts <= -256 {
        one.clone()
    } else {
        let scaled = anchor * BigUint::from(factor);
        let shift = shifts - 16;
        if shift < 0 {
            scaled >> (-shift) as usize
        } else {
            scaled << shift as usize
        }
    };

    let bounded = target.max(one).min(limit);
    let bytes = bounded.to_bytes_be();
    let mut result = [0u8; 32];
    result[32 - bytes.len()..].copy_from_slice(&bytes);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(value: u64) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[24..].copy_from_slice(&value.to_be_bytes());
        bytes
    }

    #[test]
    fn ideal_schedule_preserves_target() {
        assert_eq!(
            next_target(target(1000), target(10000), 0, 10000, 60, 13600),
            Ok(target(1000))
        );
    }

    #[test]
    fn one_hour_late_doubles_target() {
        assert_eq!(
            next_target(target(1000), target(10000), 0, 10000, 60, 17200),
            Ok(target(2000))
        );
    }

    #[test]
    fn one_hour_early_halves_target() {
        assert_eq!(
            next_target(target(1000), target(10000), 0, 10000, 60, 10000),
            Ok(target(500))
        );
    }

    #[test]
    fn target_cannot_exceed_network_limit() {
        assert_eq!(
            next_target(target(1000), target(1500), 0, 10000, 60, 17200),
            Ok(target(1500))
        );
    }

    #[test]
    fn target_cannot_be_zero() {
        assert_eq!(
            next_target(target(1), target(10000), 0, 10000, 60, 10000),
            Ok(target(1))
        );
    }

    #[test]
    fn rejects_parent_before_anchor() {
        assert_eq!(
            next_target(target(1000), target(10000), 2, 10000, 1, 10000),
            Err(DifficultyError::InvalidHeight)
        );
    }

    #[test]
    fn rejects_zero_anchor_target() {
        assert_eq!(
            next_target(target(0), target(10000), 0, 10000, 0, 10000),
            Err(DifficultyError::InvalidTarget)
        );
    }
}
