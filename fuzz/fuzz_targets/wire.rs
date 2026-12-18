#![no_main]

use libfuzzer_sys::fuzz_target;
use lolcoin_core::transfer::Utxos;
use lolcoin_core::wire::{apply_body, merkle_root, Transaction};

fuzz_target!(|data: &[u8]| {
    if let Ok(tx) = Transaction::decode(data) {
        assert_eq!(tx.encode().unwrap(), data);
        let mut body = 1u32.to_be_bytes().to_vec();
        body.extend_from_slice(data);
        let root = merkle_root([7; 32], &[data]).unwrap();
        let mut coins = Utxos::new();
        if apply_body([7; 32], 1, root, &body, &mut coins).is_err() {
            assert!(coins.is_empty());
        }
    }
});
