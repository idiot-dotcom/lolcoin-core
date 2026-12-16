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

#[test]
#[ignore = "extended devnet load test"]
fn million_headers_with_periodic_revalidation() {
    let mut chain = Chain::with_start_time(1_800_000_000).unwrap();
    let anchor = chain.anchor();
    let started = std::time::Instant::now();
    for height in 1..=1_000_000 {
        let time = anchor.timestamp + height * 60;
        let block = mine_next_block(chain.tip(), height - 1, time, &anchor, 100_000).unwrap();
        chain.append_at(block, time).unwrap();
        if height % 250_000 == 0 {
            assert_eq!(chain.height(), height);
            chain.validate().unwrap();
            eprintln!("{height} headers: {:?}", started.elapsed());
        }
    }
}
