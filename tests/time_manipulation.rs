use lolcoin_core::chain::{Chain, MAX_FUTURE_SECONDS};
use lolcoin_core::consensus::ConsensusError;
use lolcoin_core::difficulty::next_target;
use lolcoin_core::mining::mine_next_block;

#[test]
fn rejects_future_header_without_changing_chain() {
    let mut chain = Chain::new().unwrap();
    // Проверяем границу будущего времени после нескольких блоков.
    for height in 1..=12 {
        let time = height * 60;
        let block = mine_next_block(chain.tip(), chain.height(), time, &chain.anchor(), 100_000)
            .unwrap();
        chain.append_at(block, time).unwrap();
    }
    let parent = chain.tip().clone();
    let now = parent.timestamp;
    let block = mine_next_block(
        &parent,
        chain.height(),
        now + MAX_FUTURE_SECONDS + 1,
        &chain.anchor(),
        100_000,
    )
    .unwrap();
    assert_eq!(
        chain.append_at(block, now),
        Err(ConsensusError::TimestampTooFarInFuture)
    );
    assert_eq!(chain.height(), 12);
    assert_eq!(chain.tip(), &parent);
    chain.validate().unwrap();
}

#[test]
fn median_rule_allows_backward_time_but_rejects_equal_median() {
    let mut chain = Chain::new().unwrap();
    for height in 1..=12 {
        let time = height * 60;
        let block = mine_next_block(chain.tip(), chain.height(), time, &chain.anchor(), 100_000)
            .unwrap();
        chain.append_at(block, time).unwrap();
    }
    // Последние 11 меток: 120..720, медиана 420.
    let parent = chain.tip().clone();
    let rejected = mine_next_block(&parent, 12, 420, &chain.anchor(), 100_000).unwrap();
    assert_eq!(
        chain.append_at(rejected, 720),
        Err(ConsensusError::TimestampTooOld)
    );
    let accepted = mine_next_block(&parent, 12, 421, &chain.anchor(), 100_000).unwrap();
    chain.append_at(accepted, 720).unwrap();
    assert_eq!(chain.height(), 13);
    chain.validate().unwrap();
}

#[test]
fn asert_recovers_when_schedule_returns_to_anchor() {
    let chain = Chain::new().unwrap();
    let anchor = chain.anchor();
    let target_at = |height, time| {
        next_target(
            anchor.target,
            anchor.pow_limit,
            anchor.height,
            anchor.timestamp,
            height,
            time,
        )
        .unwrap()
    };
    // Ускорение повышает сложность, возвращение к графику восстанавливает target.
    assert!(target_at(60, 1800) < anchor.target);
    assert_eq!(target_at(120, 7200), anchor.target);
    assert_eq!(target_at(120, 10800), anchor.pow_limit);
}
