use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::authorization::{canonical_body, signing_message, SigningOutput};
use lolcoin_core::transaction::{OutPoint as CoreOutPoint, Transaction, TxInput, TxOutput};
use lolcoin_core::transfer::*;

const NET: [u8; 32] = [3; 32];

fn wallet(id: u8) -> SigningKey {
    // Детерминированные ключи нужны только для тестов.
    SigningKey::from_bytes(&[id; 32])
}

fn output(id: u8, amount: u64) -> Output {
    Output {
        owner: wallet(id).verifying_key().to_bytes(),
        amount,
    }
}

fn setup() -> (Transfer, Utxos) {
    let mut coins = Utxos::new();
    let mut inputs = Vec::new();
    for id in [1, 2] {
        let point = OutPoint {
            txid: [id; 32],
            index: 0,
        };
        let coin = Coin {
            output: output(id, 50),
            height: 5,
            coinbase: true,
        };
        coins.insert(point, coin);
        inputs.push(point);
    }
    let outputs = vec![output(3, 75), output(1, 20)];
    (
        Transfer {
            version: TRANSFER_VERSION,
            inputs,
            outputs,
        },
        coins,
    )
}

fn signed(tx: &Transfer, coins: &Utxos) -> [[u8; 64]; 2] {
    [0, 1].map(|index| {
        let coin = coins[&tx.inputs[index]];
        wallet((index + 1) as u8)
            .sign(&tx.signature_message(NET, index as u32, &coin).unwrap())
            .to_bytes()
    })
}

fn authorization_view(tx: &Transfer) -> (Transaction, Vec<[u8; 32]>) {
    let inputs = tx
        .inputs
        .iter()
        .map(|input| TxInput {
            previous_output: CoreOutPoint {
                transaction_id: input.txid,
                output_index: input.index,
            },
        })
        .collect();
    let outputs = tx
        .outputs
        .iter()
        .map(|output| TxOutput {
            amount: output.amount,
        })
        .collect();
    let keys = tx.outputs.iter().map(|output| output.owner).collect();
    (
        Transaction {
            version: tx.version,
            inputs,
            outputs,
        },
        keys,
    )
}

#[test]
fn maturity_fee_change_and_replay() {
    let (tx, mut coins) = setup();
    let sigs = signed(&tx, &coins);
    let before = coins.clone();
    let early = tx.apply(NET, 104, &sigs, &mut coins);
    assert_eq!(early, Err(TransferError::Immature));
    assert_eq!(coins, before);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Ok(5));
    let txid = tx.txid(NET).unwrap();
    assert_eq!(coins.len(), 2);
    for index in 0..2 {
        let coin = coins[&OutPoint { txid, index }];
        assert_eq!(coin.output, tx.outputs[index as usize]);
        assert!(!coin.coinbase);
    }
    let after = coins.clone();
    let replay = tx.apply(NET, 106, &sigs, &mut coins);
    assert_eq!(replay, Err(TransferError::Missing));
    assert_eq!(coins, after);
}

#[test]
fn signatures_bind_network_recipient_and_every_input() {
    let (mut tx, mut coins) = setup();
    let before = coins.clone();
    let mut sigs = signed(&tx, &coins);
    let bad = Err(TransferError::InvalidSignature);
    assert_eq!(tx.apply([4; 32], 105, &sigs, &mut coins), bad);
    assert_eq!(tx.apply(NET, 105, &sigs[..1], &mut coins), bad);
    sigs[1][0] ^= 1;
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), bad);
    sigs[1][0] ^= 1;
    tx.outputs[0] = output(4, 75);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), bad);
    assert_eq!(coins, before);
}

#[test]
fn signatures_bind_version_input_position_and_utxo() {
    let (tx, coins) = setup();
    let signatures = signed(&tx, &coins);
    let message0 = tx.signature_message(NET, 0, &coins[&tx.inputs[0]]).unwrap();
    let message1 = tx.signature_message(NET, 1, &coins[&tx.inputs[1]]).unwrap();
    assert_ne!(message0, message1);
    let (core_tx, output_keys) = authorization_view(&tx);
    let first_coin = coins[&tx.inputs[0]];
    assert_eq!(
        signing_message(
            &core_tx,
            &NET,
            &output_keys,
            0,
            &SigningOutput {
                amount: first_coin.output.amount,
                public_key: first_coin.output.owner,
            },
        )
        .unwrap(),
        message0
    );

    let mut swapped = signatures;
    swapped.swap(0, 1);
    let mut state = coins.clone();
    assert_eq!(
        tx.apply(NET, 105, &swapped, &mut state),
        Err(TransferError::InvalidSignature)
    );
    assert_eq!(state, coins);

    let mut changed_version = tx.clone();
    changed_version.version += 1;
    assert_eq!(
        changed_version.txid(NET),
        Err(TransferError::InvalidVersion)
    );

    let mut changed_coin = coins[&tx.inputs[0]];
    changed_coin.output.amount += 1;
    let changed_message = tx.signature_message(NET, 0, &changed_coin).unwrap();
    assert_ne!(message0, changed_message);
    assert!(wallet(1)
        .verifying_key()
        .verify_strict(
            &changed_message,
            &ed25519_dalek::Signature::from_bytes(&signatures[0])
        )
        .is_err());

    let mut changed_key_coin = coins[&tx.inputs[0]];
    changed_key_coin.output.owner = wallet(4).verifying_key().to_bytes();
    let changed_key_message = tx.signature_message(NET, 0, &changed_key_coin).unwrap();
    assert!(wallet(1)
        .verifying_key()
        .verify_strict(
            &changed_key_message,
            &ed25519_dalek::Signature::from_bytes(&signatures[0])
        )
        .is_err());

    let mut changed_state = coins.clone();
    changed_state.get_mut(&tx.inputs[0]).unwrap().output.amount += 1;
    let before = changed_state.clone();
    assert_eq!(
        tx.apply(NET, 105, &signatures, &mut changed_state),
        Err(TransferError::InvalidSignature)
    );
    assert_eq!(changed_state, before);

    let mut reordered = tx.clone();
    reordered.inputs.reverse();
    let mut reordered_state = coins.clone();
    assert_eq!(
        reordered.apply(NET, 105, &signatures, &mut reordered_state),
        Err(TransferError::InvalidSignature)
    );
    assert_eq!(reordered_state, coins);
}

#[test]
fn canonical_body_has_stable_big_endian_encoding() {
    let tx = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![OutPoint {
            txid: [1; 32],
            index: 2,
        }],
        outputs: vec![Output {
            amount: 5,
            owner: [4; 32],
        }],
    };
    let body = tx.encode_body().unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(&[0, 0, 0, 1]); // version
    expected.push(0);
    expected.extend_from_slice(&[0, 0, 0, 1]); // input count
    expected.extend_from_slice(&[1; 32]); // txid
    expected.extend_from_slice(&[0, 0, 0, 2]); // outpoint index
    expected.extend_from_slice(&[0, 0, 0, 1]); // output count
    expected.extend_from_slice(&5u64.to_be_bytes());
    expected.push(1); // Ed25519 condition
    expected.extend_from_slice(&[4; 32]);
    assert_eq!(body, expected);
    assert_eq!(body.len(), 90);

    let (core_tx, output_keys) = authorization_view(&tx);
    assert_eq!(canonical_body(&core_tx, &output_keys).unwrap(), body);
}

#[test]
fn invalid_values_and_duplicate_inputs_are_atomic() {
    use TransferError::*;

    let (tx, mut coins) = setup();
    let before = coins.clone();
    let mut cases = Vec::new();
    let mut duplicate = tx.clone();
    duplicate.inputs[1] = duplicate.inputs[0];
    cases.push((duplicate, Duplicate));
    for (amount, error) in [(0, InvalidAmount), (81, Overspend), (u64::MAX, Overspend)] {
        let mut changed = tx.clone();
        changed.outputs[0].amount = amount;
        cases.push((changed, error));
    }
    for (candidate, error) in cases {
        let sigs = signed(&candidate, &coins);
        assert_eq!(candidate.apply(NET, 105, &sigs, &mut coins), Err(error));
        assert_eq!(coins, before);
    }
}

#[test]
fn invalid_owner_collision_is_atomic() {
    use TransferError::*;

    let (mut tx, mut coins) = setup();
    tx.outputs[0].owner = [0; 32];
    let sigs = signed(&tx, &coins);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Err(InvalidKey));
    tx.outputs[0] = output(3, 75);
    let sigs = signed(&tx, &coins);
    let point = OutPoint {
        txid: tx.txid(NET).unwrap(),
        index: 1,
    };
    coins.insert(point, coins[&tx.inputs[0]]);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Err(Collision));
    coins.remove(&point);
    assert_eq!(coins, setup().1);
}

#[test]
fn aggregate_input_and_output_totals_use_u128() {
    let (mut tx, mut coins) = setup();
    for coin in coins.values_mut() {
        coin.output.amount = u64::MAX;
        coin.coinbase = false;
    }
    tx.outputs = vec![output(3, u64::MAX), output(4, 1)];
    let signatures = signed(&tx, &coins);
    let total_inputs = u128::from(u64::MAX) * 2;
    let total_outputs = u128::from(u64::MAX) + 1;
    assert_eq!(
        tx.apply(NET, 105, &signatures, &mut coins),
        Ok(total_inputs - total_outputs)
    );
}

#[test]
fn empty_and_oversized_transfers_are_rejected() {
    let (mut tx, _) = setup();
    tx.outputs.clear();
    assert_eq!(tx.txid(NET), Err(TransferError::Empty));
    tx.outputs = vec![output(1, 1); 25_000];
    assert_eq!(tx.txid(NET), Err(TransferError::TooLarge));
}

#[test]
fn rejects_coin_created_after_candidate_height_atomically() {
    let (tx, mut coins) = setup();
    for coin in coins.values_mut() {
        coin.coinbase = false;
    }
    let signatures = signed(&tx, &coins);
    let before = coins.clone();
    assert_eq!(
        tx.apply(NET, 4, &signatures, &mut coins),
        Err(TransferError::Immature)
    );
    assert_eq!(coins, before);
}

#[test]
fn transfer_batch_applies_ordered_dependencies_and_sums_fees() {
    let (sample, mut coins) = setup();
    let first_input = sample.inputs[0];
    let first = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![first_input],
        outputs: vec![output(3, 40)],
    };
    let first_signature = wallet(1)
        .sign(
            &first
                .signature_message(NET, 0, &coins[&first_input])
                .unwrap(),
        )
        .to_bytes();
    let first_signatures = [first_signature];

    let first_outpoint = OutPoint {
        txid: first.txid(NET).unwrap(),
        index: 0,
    };
    let mut preview = coins.clone();
    assert_eq!(
        first.apply(NET, 105, &first_signatures, &mut preview),
        Ok(10)
    );
    let second = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![first_outpoint],
        outputs: vec![output(4, 35)],
    };
    let second_signature = wallet(3)
        .sign(
            &second
                .signature_message(NET, 0, &preview[&first_outpoint])
                .unwrap(),
        )
        .to_bytes();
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

    assert_eq!(apply_transfer_batch(NET, 105, &batch, &mut coins), Ok(15));
    assert!(!coins.contains_key(&first_input));
    assert!(!coins.contains_key(&first_outpoint));
    assert!(coins.contains_key(&sample.inputs[1]));
    assert!(coins.contains_key(&OutPoint {
        txid: second.txid(NET).unwrap(),
        index: 0,
    }));
}

#[test]
fn transfer_batch_rejects_cross_transaction_double_spend_atomically() {
    let (sample, mut coins) = setup();
    let input = sample.inputs[0];
    let first = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![input],
        outputs: vec![output(3, 40)],
    };
    let second = Transfer {
        version: TRANSFER_VERSION,
        inputs: vec![input],
        outputs: vec![output(4, 35)],
    };
    let first_signature = wallet(1)
        .sign(&first.signature_message(NET, 0, &coins[&input]).unwrap())
        .to_bytes();
    let second_signature = wallet(1)
        .sign(&second.signature_message(NET, 0, &coins[&input]).unwrap())
        .to_bytes();
    let first_signatures = [first_signature];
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

    assert_eq!(
        apply_transfer_batch(NET, 105, &batch, &mut coins),
        Err(TransferError::Missing)
    );
    assert_eq!(coins, before);
}

fn check_layout(ru: &str, en: &str) {
    let ru = ru.replace("\r\n", "\n");
    let en = en.replace("\r\n", "\n");
    let (_, block) = ru.split_once("```text\n").unwrap();
    let schema = block.split_once("```").unwrap().0;
    assert!(en.contains(schema));
    let formula = "commitment = SHA256(\"LOLCOIN/TX-BODY/V1\" || network_id || canonical_body)";
    assert!(schema.contains(formula));
    for doc in [ru, en] {
        let widths: Vec<_> = doc
            .lines()
            .filter_map(|line| line.strip_prefix("| ")?.strip_suffix(" |"))
            .filter_map(|row| row.rsplit_once(" | "))
            .map(|(_, width)| width)
            .filter(|width| width.starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        let body = ["4", "1", "4", "32 + 4", "4", "8 + 1 + 32"];
        let message = ["18", "32", "32", "4", "8", "1 + 32"];
        assert_eq!(widths, [body.as_slice(), message.as_slice()].concat());
    }
}

const RU_LAYOUT: &str = include_str!("../docs/SIGNATURES.md");
const EN_LAYOUT: &str = include_str!("../docs/SIGNATURES.en.md");

#[test]
fn signature_docs_accept_mixed_checkout_line_endings() {
    let ru = RU_LAYOUT.replace("\r\n", "\n");
    let en = EN_LAYOUT.replace("\r\n", "\n");
    check_layout(&ru.replace('\n', "\r\n"), &en);
    check_layout(&ru, &en.replace('\n', "\r\n"));
}

#[test]
fn documented_v1_layout_matches_both_signing_apis() {
    use sha2::{Digest, Sha256};

    check_layout(RU_LAYOUT, EN_LAYOUT);
    let (tx, coins) = setup();
    let (core, keys) = authorization_view(&tx);
    let mut hash = Sha256::new();
    hash.update(b"LOLCOIN/TX-BODY/V1");
    hash.update(NET);
    hash.update(canonical_body(&core, &keys).unwrap());
    let commitment: [u8; 32] = hash.finalize().into();
    assert_eq!(tx.txid(NET).unwrap(), commitment);

    for index in [0u32, 1] {
        let coin = coins[&tx.inputs[index as usize]];
        let previous = SigningOutput {
            amount: coin.output.amount,
            public_key: coin.output.owner,
        };
        let mut expected = b"LOLCOIN/TX-SIGN/V1".to_vec();
        expected.extend_from_slice(&NET);
        expected.extend_from_slice(&commitment);
        expected.extend_from_slice(&index.to_be_bytes());
        expected.extend_from_slice(&previous.amount.to_be_bytes());
        expected.push(1);
        expected.extend_from_slice(&previous.public_key);
        assert_eq!(expected.len(), 127);
        let actual = signing_message(&core, &NET, &keys, index, &previous).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(tx.signature_message(NET, index, &coin).unwrap(), expected);
    }
}
