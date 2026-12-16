use ed25519_dalek::{Signer, SigningKey};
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
    (Transfer { inputs, outputs }, coins)
}

fn signed(tx: &Transfer) -> [[u8; 64]; 2] {
    let digest = tx.digest(NET).unwrap();
    [1, 2].map(|id| wallet(id).sign(&digest).to_bytes())
}

#[test]
fn maturity_fee_change_and_replay() {
    let (tx, mut coins) = setup();
    let sigs = signed(&tx);
    let before = coins.clone();
    let early = tx.apply(NET, 104, &sigs, &mut coins);
    assert_eq!(early, Err(TransferError::Immature));
    assert_eq!(coins, before);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Ok(5));
    let txid = tx.digest(NET).unwrap();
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
    let mut sigs = signed(&tx);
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
fn invalid_values_and_duplicate_inputs_are_atomic() {
    use TransferError::*;

    let (tx, mut coins) = setup();
    let before = coins.clone();
    let mut cases = Vec::new();
    let mut duplicate = tx.clone();
    duplicate.inputs[1] = duplicate.inputs[0];
    cases.push((duplicate, Duplicate));
    for (amount, error) in [(0, InvalidAmount), (81, Overspend), (u64::MAX, Overflow)] {
        let mut changed = tx.clone();
        changed.outputs[0].amount = amount;
        cases.push((changed, error));
    }
    for (candidate, error) in cases {
        let sigs = signed(&candidate);
        assert_eq!(candidate.apply(NET, 105, &sigs, &mut coins), Err(error));
        assert_eq!(coins, before);
    }
}

#[test]
fn invalid_owner_collision_and_input_overflow() {
    use TransferError::*;

    let (mut tx, mut coins) = setup();
    tx.outputs[0].owner = [0; 32];
    let sigs = signed(&tx);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Err(InvalidKey));
    tx.outputs[0] = output(3, 75);
    let sigs = signed(&tx);
    let point = OutPoint {
        txid: tx.digest(NET).unwrap(),
        index: 1,
    };
    coins.insert(point, coins[&tx.inputs[0]]);
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Err(Collision));
    coins.remove(&point);
    coins.get_mut(&tx.inputs[0]).unwrap().output.amount = u64::MAX;
    assert_eq!(tx.apply(NET, 105, &sigs, &mut coins), Err(Overflow));
}

#[test]
fn empty_and_oversized_transfers_are_rejected() {
    let (mut tx, _) = setup();
    tx.outputs.clear();
    assert_eq!(tx.digest(NET), Err(TransferError::Empty));
    tx.outputs = vec![output(1, 1); 25_000];
    assert_eq!(tx.digest(NET), Err(TransferError::TooLarge));
}

#[test]
fn rejects_coin_created_after_candidate_height_atomically() {
    let (tx, mut coins) = setup();
    for coin in coins.values_mut() {
        coin.coinbase = false;
    }
    let signatures = signed(&tx);
    let before = coins.clone();
    assert_eq!(
        tx.apply(NET, 4, &signatures, &mut coins),
        Err(TransferError::Immature)
    );
    assert_eq!(coins, before);
}
