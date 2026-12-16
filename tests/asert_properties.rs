use lolcoin_core::difficulty::next_target;

fn target(value: u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[24..].copy_from_slice(&value.to_be_bytes());
    bytes
}

#[test]
fn fractional_exponents_match_mathematical_oracle() {
    // Вещественная формула используется только как независимый ориентир в тесте.
    let base = 1_000_000_000u64;
    let limit = 100_000_000_000u64;
    for drift in -18_000i64..=18_000 {
        let result = next_target(
            target(base),
            target(limit),
            0,
            20_000,
            0,
            (20_000 + drift) as u64,
        )
        .unwrap();
        let actual = u64::from_be_bytes(result[24..].try_into().unwrap());
        let expected = base as f64 * 2f64.powf(drift as f64 / 3600.0);
        assert!((actual as f64 / expected - 1.0).abs() < 0.001);
    }
}

#[test]
fn target_is_monotonic_with_parent_time() {
    let mut previous = target(0);
    for time in 0..=20_000 {
        let current =
            next_target(target(1_000_000), target(10_000_000), 0, 10_000, 0, time).unwrap();
        assert!(current >= previous);
        previous = current;
    }
}
