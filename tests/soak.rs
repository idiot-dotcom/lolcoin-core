use lolcoin_core::chain::Chain;
use lolcoin_core::mining::mine_next_block;
use std::time::{Duration, Instant};

#[test]
#[ignore = "two-hour devnet soak"]
fn sustained_validation() {
    let started = Instant::now();
    let mut rounds = 0u64;
    // Один процесс, но ограниченная длина цепочки. Между циклами память освобождается.
    while started.elapsed() < Duration::from_secs(7200) {
        let mut chain = Chain::with_start_time(1_800_000_000 + rounds).unwrap();
        let anchor = chain.anchor();
        for height in 1..=100_000 {
            let time = anchor.timestamp + height * 60;
            let block = mine_next_block(chain.tip(), height - 1, time, &anchor, 100_000).unwrap();
            chain.append_at(block, time).unwrap();
        }
        chain.validate().unwrap();
        assert_eq!(chain.height(), 100_000);
        rounds += 1;
        if rounds == 1 || rounds.is_multiple_of(25) {
            eprintln!("round={rounds} elapsed={:?}", started.elapsed());
        }
    }
    let total = rounds * 100_000;
    eprintln!("total_headers={total} elapsed={:?}", started.elapsed());
}
