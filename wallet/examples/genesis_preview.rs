//! Candidate vector only. Never writes or selects a genesis.
use lolcoin_core::devnet::{Chain, Header};
use lolcoin_core::genesis::{DEVNET_POW_LIMIT, GENESIS_TIMESTAMP};
use lolcoin_core::wire::merkle_root;

fn main() {
    let mut header = Header {
        version: 2,
        previous_hash: [0; 32],
        root: merkle_root([0; 32], &[]).unwrap(),
        timestamp: GENESIS_TIMESTAMP,
        nonce: 0,
    };
    for nonce in 0..100_000 {
        header.nonce = nonce;
        if header.hash() <= DEVNET_POW_LIMIT {
            assert_ne!(header.hash(), Chain::new().unwrap().network_id());
            println!("nonce={nonce}");
            println!("header={:02x?}", header.encode());
            println!("hash={:02x?}", header.hash());
            return;
        }
    }
    panic!("no candidate within lab limit");
}
