use lolcoin_core::chain::Chain;
use lolcoin_core::difficulty::next_target;
use lolcoin_core::genesis::devnet_anchor;
use lolcoin_core::mining::mine_next_block;

fn target(value: u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[24..].copy_from_slice(&value.to_be_bytes());
    bytes
}

#[test]
fn half_hour_drift_approximates_square_root_of_two() {
    // Независимый математический ориентир: 2^0.5 ≈ 1.414214.
    let result = next_target(target(1_000_000), target(10_000_000), 0, 0, 0, 1800).unwrap();
    let value = u64::from_be_bytes(result[24..].try_into().unwrap());
    assert!((1_413_000..=1_415_000).contains(&value));
}

#[test]
fn extreme_late_timestamp_saturates_at_limit() {
    assert_eq!(
        next_target(target(100), target(1000), 0, 0, 0, u64::MAX),
        Ok(target(1000))
    );
}

#[test]
fn extreme_height_saturates_at_minimum() {
    assert_eq!(
        next_target(target(100), target(1000), 0, 0, u64::MAX, 0),
        Ok(target(1))
    );
}

#[test]
fn anchor_above_limit_is_rejected() {
    assert!(next_target(target(1001), target(1000), 0, 0, 0, 0).is_err());
}

#[test]
fn mines_and_validates_one_thousand_headers() {
    // Используем виртуальное время: тест не ждёт реальные 60 секунд.
    let mut chain = Chain::new().unwrap();
    for height in 1..=1000 {
        let header = mine_next_block(
            chain.tip(),
            chain.height(),
            height * 60,
            &devnet_anchor(),
            100_000,
        )
        .unwrap();
        chain.append(header).unwrap();
    }
    assert_eq!(chain.height(), 1000);
    assert_eq!(chain.validate(), Ok(()));
}
