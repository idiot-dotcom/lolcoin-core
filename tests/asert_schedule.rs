use lolcoin_core::difficulty::next_target;

#[test]
fn independent_hourly_schedule() {
    // 120 интервалов по 60 секунд. Каждые 3600 секунд отклонения
    // дают точный множитель 2 без дробного приближения ASERT.
    let mut base = [0; 32];
    base[12] = 32;
    for (elapsed, byte) in [(0, 8), (3600, 16), (7200, 32), (10800, 64), (14400, 128)] {
        let mut expected = [0; 32];
        expected[12] = byte;
        let actual = next_target(base, [255; 32], 7, 500, 127, 500 + elapsed);
        assert_eq!(actual, Ok(expected));
    }
}
