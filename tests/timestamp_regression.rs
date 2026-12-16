use lolcoin_core::chain::Chain;
use lolcoin_core::consensus::ConsensusError;
use lolcoin_core::genesis::devnet_anchor;
use lolcoin_core::mining::mine_next_block;

#[test]
fn future_time_boundaries() {
    for offset in [7199, 7200, 7201] {
        let mut chain = Chain::new().unwrap();
        let header =
            mine_next_block(chain.tip(), 0, 100 + offset, &devnet_anchor(), 100_000).unwrap();
        let result = chain.append_at(header, 100);
        if offset <= 7200 {
            assert_eq!(result, Ok(()));
            assert_eq!(chain.validate(), Ok(()));
        } else {
            assert_eq!(result, Err(ConsensusError::TimestampTooFarInFuture));
            assert_eq!(chain.height(), 0);
        }
    }
}

#[test]
fn median_time_boundaries() {
    for timestamp in [359, 360, 361] {
        let mut chain = Chain::new().unwrap();
        for height in 1..=11 {
            let header = mine_next_block(
                chain.tip(),
                chain.height(),
                height * 60,
                &devnet_anchor(),
                100_000,
            )
            .unwrap();
            chain.append_at(header, 1000).unwrap();
        }
        // Медиана последних 11 заголовков равна 360.
        let header = mine_next_block(
            chain.tip(),
            chain.height(),
            timestamp,
            &devnet_anchor(),
            100_000,
        )
        .unwrap();
        let result = chain.append_at(header, 1000);
        if timestamp <= 360 {
            assert_eq!(result, Err(ConsensusError::TimestampTooOld));
            assert_eq!(chain.height(), 11);
        } else {
            assert_eq!(result, Ok(()));
            assert_eq!(chain.validate(), Ok(()));
        }
    }
}
