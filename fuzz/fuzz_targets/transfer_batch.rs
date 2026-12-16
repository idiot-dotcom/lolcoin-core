#![no_main]

use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use lolcoin_core::transfer::{
    apply_transfer_batch, Coin, OutPoint, Output, SignedTransferRef, Transfer, TransferError,
    Utxos, TRANSFER_VERSION,
};

const NETWORK: [u8; 32] = [7; 32];

fn signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn output(owner: &SigningKey, amount: u64) -> Output {
    Output {
        owner: owner.verifying_key().to_bytes(),
        amount,
    }
}

fuzz_target!(|input: &[u8]| {
    let first_byte = input.first().copied().unwrap_or_default();
    let second_byte = input.get(1).copied().unwrap_or_default();
    let mode = first_byte % 3;
    let owner = signing_key(1);
    let recipient = signing_key(2);
    let origin = OutPoint {
        txid: [1; 32],
        index: 0,
    };
    let mut coins = Utxos::new();
    coins.insert(
        origin,
        Coin {
            output: output(&owner, 100),
            height: 1,
            coinbase: false,
        },
    );

    let first_amount = u64::from(second_byte) % 99 + 1;
    let first = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![origin],
        outputs: vec![output(&recipient, first_amount)],
    };
    let first_signature = owner
        .sign(
            &first
                .signature_message(NETWORK, 0, &coins[&origin])
                .unwrap(),
        )
        .to_bytes();
    let first_signatures = [first_signature];
    let first_txid = first.txid(NETWORK).unwrap();

    let second_input = if mode == 0 {
        origin
    } else {
        OutPoint {
            txid: first_txid,
            index: 0,
        }
    };
    let second_amount = if mode == 0 {
        1
    } else {
        u64::from(input.get(2).copied().unwrap_or_default()) % first_amount + 1
    };
    let second = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![second_input],
        outputs: vec![output(&owner, second_amount)],
    };
    let second_coin = if mode == 0 {
        coins[&origin]
    } else {
        Coin {
            output: first.outputs[0],
            height: 100,
            coinbase: false,
        }
    };
    let mut second_signature = recipient
        .sign(
            &second
                .signature_message(NETWORK, 0, &second_coin)
                .unwrap(),
        )
        .to_bytes();

    if mode == 0 {
        // Для double-spend сценария второй расход подписан владельцем origin.
        second_signature = owner
            .sign(
                &second
                    .signature_message(NETWORK, 0, &second_coin)
                    .unwrap(),
            )
            .to_bytes();
    } else if mode == 2 {
        second_signature[0] ^= 1;
    }
    let second_signatures = [second_signature];
    let batch = [
        SignedTransferRef {
            transfer: &first,
            signatures: &first_signatures,
        },
        SignedTransferRef {
            transfer: &second,
            signatures: &second_signatures,
        },
    ];
    let before = coins.clone();
    let result = apply_transfer_batch(NETWORK, 100, &batch, &mut coins);

    match mode {
        0 => {
            assert_eq!(result, Err(TransferError::Missing));
            assert_eq!(coins, before);
        }
        1 => {
            assert_eq!(result, Ok(u128::from(100 - second_amount)));
            assert!(!coins.contains_key(&origin));
            assert!(!coins.contains_key(&OutPoint {
                txid: first_txid,
                index: 0,
            }));
            assert!(coins.contains_key(&OutPoint {
                txid: second.txid(NETWORK).unwrap(),
                index: 0,
            }));
        }
        2 => {
            assert_eq!(result, Err(TransferError::InvalidSignature));
            assert_eq!(coins, before);
        }
        _ => unreachable!(),
    }
});
