use lolcoin_core::devnet::v2::{Chain, Origin};

fn main() {
    let chain = Chain::start(Origin::Closed).unwrap();
    let header = chain.tip();
    assert_ne!(header.hash(), Chain::new().unwrap().checkpoint().network);
    println!("nonce={}", header.nonce);
    println!("header={:02x?}", header.encode());
    println!("hash={:02x?}", header.hash());
}
