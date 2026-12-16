use lolcoin_core::chain::Chain;

#[test]
fn rejects_epoch_without_a_successor() {
    assert!(Chain::with_start_time(u64::MAX).is_err());
}
