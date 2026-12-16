use lolcoin_core::chain::Chain;
use lolcoin_core::genesis::devnet_anchor;
use lolcoin_core::mining::mine_next_block;

#[test]
#[ignore = "long-running devnet load test"]
fn validates_one_hundred_thousand_headers() {
    let mut chain = Chain::new().unwrap();
    let started = std::time::Instant::now();
    for height in 1..=100_000 {
        let timestamp = height * 60;
        let header = mine_next_block(
            chain.tip(),
            chain.height(),
            timestamp,
            &devnet_anchor(),
            100_000,
        )
        .unwrap();
        chain.append_at(header, timestamp).unwrap();
        if height == 10_000 {
            assert_eq!(chain.validate(), Ok(()));
            eprintln!("10k headers: {:?}", started.elapsed());
        }
    }
    assert_eq!(chain.height(), 100_000);
    assert_eq!(chain.validate(), Ok(()));
    eprintln!("100k headers: {:?}", started.elapsed());
}
