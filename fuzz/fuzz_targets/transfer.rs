#![no_main]

use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use lolcoin_core::transfer::{
    Coin, OutPoint, Output, Transfer, TransferError, Utxos, TRANSFER_VERSION,
};

const NETWORK: [u8; 32] = [9; 32];

fn signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn output(owner: &SigningKey, amount: u64) -> Output {
    Output {
        owner: owner.verifying_key().to_bytes(),
        amount,
    }
}

fuzz_target!(|input: (u8, u64, u64, u16)| {
    let (mode, amount, height, count) = input;
    let owner = signing_key(1);
    let recipient = signing_key(2);
    let outpoint = OutPoint { txid: [1; 32], index: 0 };
    let mut coins = Utxos::new();
    coins.insert(outpoint, Coin {
        output: output(&owner, 100),
        height: 5,
        coinbase: false,
    });
    let mut tx = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![outpoint],
        outputs: vec![output(&recipient, 90)],
    };

    match mode % 11 {
        0 => {}
        1 => tx.outputs[0].amount = amount,
        2 => {}
        3 => tx.outputs[0].owner = [0; 32],
        4 => tx.inputs.push(outpoint),
        5 => tx.inputs[0].txid[0] ^= 1,
        6 => coins.get_mut(&outpoint).unwrap().coinbase = true,
        7 => {}
        8 => {
            let second = OutPoint { txid: [2; 32], index: 0 };
            tx.inputs.push(second);
            coins.insert(second, Coin {
                output: output(&owner, 1),
                height: 5,
                coinbase: false,
            });
            coins.get_mut(&outpoint).unwrap().output.amount = u64::MAX;
        }
        9 => {}
        10 => tx.outputs = vec![output(&recipient, 90); usize::from(count)],
        _ => unreachable!("mode is reduced modulo 11"),
    }

    if mode % 11 == 7 {
        if let Ok(txid) = tx.txid(NETWORK) {
            coins.insert(OutPoint { txid, index: 0 }, Coin {
                output: output(&owner, 1),
                height: 0,
                coinbase: false,
            });
        }
    }
    let before = coins.clone();
    let mut signatures = tx.inputs.iter().enumerate()
        .map(|(index, point)| {
            let coin = coins.get(point).copied().unwrap_or(Coin {
                output: output(&owner, 100),
                height: 5,
                coinbase: false,
            });
            let message = tx.signature_message(NETWORK, index as u32, &coin).unwrap_or_default();
            owner.sign(&message).to_bytes()
        })
        .collect::<Vec<_>>();
    if mode % 11 == 2 && !signatures.is_empty() {
        signatures[0][0] ^= 1;
    }
    if mode % 11 == 9 {
        signatures.clear();
    }

    let apply_height = if mode % 11 == 6 { height } else { 105 };
    let result = tx.apply(NETWORK, apply_height, &signatures, &mut coins);
    let expected_error = match mode % 11 {
        1 if amount == 0 => Some(TransferError::InvalidAmount),
        1 if amount > 100 => Some(TransferError::Overspend),
        2 => Some(TransferError::InvalidSignature),
        3 => Some(TransferError::InvalidKey),
        4 => Some(TransferError::Duplicate),
        5 => Some(TransferError::Missing),
        6 if height < 5 || height - 5 < 100 => Some(TransferError::Immature),
        7 => Some(TransferError::Collision),
        9 => Some(TransferError::InvalidSignature),
        10 if count == 0 => Some(TransferError::Empty),
        10 if 113u128 + 41 * u128::from(count) > 1_000_000 => Some(TransferError::TooLarge),
        10 if count > 1 => Some(TransferError::Overspend),
        _ => None,
    };

    if let Some(error) = expected_error {
        assert_eq!(result, Err(error));
        assert_eq!(coins, before);
    } else {
        let fee = result.expect("valid transfer must apply");
        let input_total = if mode % 11 == 8 {
            u128::from(u64::MAX) + 1
        } else {
            100
        };
        let output_total = tx
            .outputs
            .iter()
            .map(|output| u128::from(output.amount))
            .sum::<u128>();
        assert_eq!(fee + output_total, input_total);
        assert!(!coins.contains_key(&outpoint));
        let txid = tx.txid(NETWORK).unwrap();
        assert_eq!(coins[&OutPoint { txid, index: 0 }].output, tx.outputs[0]);
    }
});
