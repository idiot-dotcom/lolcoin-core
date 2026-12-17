use ed25519_dalek::{Signer, SigningKey};
use lolcoin_core::transfer::*;
use lolcoin_core::wire::{apply_body, merkle_root, Error, Transaction, BLOCK_LIMIT, HEADER_SIZE};
use lolcoin_core::BLOCK_SUBSIDY;
use sha2::{Digest, Sha256};

const NET: [u8; 32] = [7; 32];

fn output(amount: u64) -> Output {
    let owner = SigningKey::from_bytes(&[1; 32]).verifying_key().to_bytes();
    Output { amount, owner }
}

fn reward(amount: u64) -> Vec<u8> {
    Transaction::Coinbase(101, vec![output(amount)])
        .encode()
        .unwrap()
}

fn fixture() -> (Utxos, Vec<u8>) {
    let point = OutPoint {
        txid: [3; 32],
        index: 2,
    };
    let coin = Coin {
        output: output(50),
        height: 1,
        coinbase: true,
    };
    let tx = Transfer {
        version: 1,
        inputs: vec![point],
        outputs: vec![output(45)],
    };
    let message = tx.signature_message(NET, 0, &coin).unwrap();
    let sig = SigningKey::from_bytes(&[1; 32]).sign(&message).to_bytes();
    let bytes = Transaction::Regular(tx, vec![sig]).encode().unwrap();
    (Utxos::from([(point, coin)]), bytes)
}

fn apply(txs: &[&[u8]], coins: &mut Utxos) -> Result<u128, Error> {
    let mut body = (txs.len() as u32).to_be_bytes().to_vec();
    body.extend(txs.concat());
    let root = merkle_root(NET, txs).unwrap();
    apply_body(NET, 101, root, &body, coins)
}

#[test]
fn regular_and_coinbase_round_trip_and_reject_all_truncations() {
    for bytes in [fixture().1, reward(1)] {
        let tx = Transaction::decode(&bytes).unwrap();
        assert_eq!(tx.encode().unwrap(), bytes);
        for end in 0..bytes.len() {
            assert!(Transaction::decode(&bytes[..end]).is_err());
        }
        let mut extra = bytes;
        extra.push(0);
        assert_eq!(Transaction::decode(&extra).unwrap_err(), Error::Trailing);
    }
}

#[test]
fn wire_offsets_and_invalid_fields() {
    let (_, bytes) = fixture();
    assert_eq!(bytes.len(), 154);
    assert_eq!(&bytes[..9], &[0, 0, 0, 1, 0, 0, 0, 0, 1]);
    assert_eq!(&bytes[9..41], &[3; 32]);
    assert_eq!(&bytes[41..49], &[0, 0, 0, 2, 0, 0, 0, 1]);
    assert_eq!(&bytes[49..57], &45u64.to_be_bytes());
    assert_eq!(bytes[57], 1);
    assert_eq!(&bytes[58..90], &output(45).owner);
    for (offset, error) in [
        (3, Error::Version),
        (4, Error::Kind),
        (5, Error::Count),
        (45, Error::Count),
        (57, Error::Condition),
    ] {
        let mut bad = bytes.clone();
        bad[offset] = 255;
        assert_eq!(Transaction::decode(&bad).unwrap_err(), error);
    }
}

#[test]
fn coinbase_collects_fees_and_is_locked() {
    let (mut coins, tx) = fixture();
    let cb = reward(BLOCK_SUBSIDY + 5);
    assert_eq!(apply(&[&cb, &tx], &mut coins), Ok(5));
    assert_eq!(coins.len(), 2);
    let coin = coins.values().find(|c| c.coinbase).unwrap();
    assert_eq!(coin.height, 101);
    assert_eq!(coin.output, output(BLOCK_SUBSIDY + 5));
}

#[test]
fn late_failure_rolls_back_reward_and_transfers() {
    let (mut coins, tx) = fixture();
    let before = coins.clone();
    let cb = reward(BLOCK_SUBSIDY + 6);
    assert_eq!(apply(&[&cb, &tx], &mut coins), Err(Error::Reward));
    assert_eq!(coins, before);
    let duplicate = Error::Transfer(TransferError::Missing);
    assert_eq!(apply(&[&cb, &tx, &tx], &mut coins), Err(duplicate));
    assert_eq!(coins, before);
}

#[test]
fn coinbase_must_be_unique_first_and_at_correct_height() {
    let (mut coins, tx) = fixture();
    let before = coins.clone();
    let cb = reward(1);
    let mut wrong = cb.clone();
    wrong[12] = 100;
    let groups = [vec![&tx[..]], vec![&cb[..], &cb[..]], vec![&wrong[..]]];
    for group in groups {
        assert_eq!(apply(&group, &mut coins), Err(Error::Coinbase));
        assert_eq!(coins, before);
    }
}

#[test]
fn block_size_includes_header() {
    let mut coins = Utxos::new();
    let mut bytes = vec![0; BLOCK_LIMIT - HEADER_SIZE];
    let check = |data: &[u8], state: &mut Utxos| apply_body(NET, 1, NET, data, state);
    assert_eq!(check(&bytes, &mut coins), Err(Error::Count));
    bytes.push(0);
    assert_eq!(check(&bytes, &mut coins), Err(Error::Size));
    assert!(coins.is_empty());
}

#[test]
fn merkle_odd_leaf_and_signature_commitment() {
    let (_, mut tx) = fixture();
    let hash = |parts: &[&[u8]]| -> [u8; 32] { Sha256::digest(parts.concat()).into() };
    let leaf = |x: &[u8]| hash(&[b"LOLCOIN/BLOCK-TX-LEAF/V1", &NET, x]);
    let node = |a: &[u8], b: &[u8]| hash(&[b"LOLCOIN/BLOCK-TX-NODE/V1", a, b]);
    let domain = b"LOLCOIN/BLOCK-TX-ROOT/V1";
    let root = |n: u32, x: &[u8]| hash(&[domain, &n.to_be_bytes(), x]);
    let pair = node(&leaf(b"a"), &leaf(b"b"));
    assert_eq!(merkle_root(NET, &[]), Ok(root(0, &[])));
    assert_eq!(merkle_root(NET, &[b"a"]), Ok(root(1, &leaf(b"a"))));
    assert_eq!(merkle_root(NET, &[b"a", b"b"]), Ok(root(2, &pair)));
    let expected = root(3, &node(&pair, &leaf(&tx)));
    assert_eq!(merkle_root(NET, &[b"a", b"b", &tx]), Ok(expected));
    tx[90] ^= 1;
    assert_ne!(merkle_root(NET, &[b"a", b"b", &tx]), Ok(expected));
}

// Байтовые векторы для независимой сверки в CI. Ключ и подпись синтетические.
#[test]
fn wire_vectors() {
    fn emit(name: &str, bytes: &[u8]) {
        println!("VECTOR {name} {bytes:02x?}");
    }

    let chain = lolcoin_core::devnet::Chain::new().unwrap();
    emit("genesis", &chain.tip().encode());
    emit("network", &chain.network_id());
    let out = Output {
        owner: [4; 32],
        amount: 5,
    };
    let previous = Coin {
        output: out,
        height: 1,
        coinbase: false,
    };
    let tx = Transfer {
        version: 1,
        inputs: vec![OutPoint {
            txid: [3; 32],
            index: 2,
        }],
        outputs: vec![out],
    };
    emit("body", &tx.encode_body().unwrap());
    emit("txid", &tx.txid(NET).unwrap());
    let message = tx.signature_message(NET, 0, &previous).unwrap();
    emit("message", &message);
    let regular = Transaction::Regular(tx, vec![[6; 64]]).encode().unwrap();
    let cb = Transaction::Coinbase(101, vec![out]).encode().unwrap();
    emit("regular", &regular);
    emit("coinbase", &cb);
    let mut altered = regular.clone();
    altered[90] ^= 1;
    let leaves = [cb.as_slice(), regular.as_slice(), altered.as_slice()];
    for n in 0..=3 {
        let root = merkle_root(NET, &leaves[..n]).unwrap();
        emit(&format!("root{n}"), &root);
    }
}

#[test]
fn wrong_root_or_bad_signature_preserves_utxos() {
    let (mut coins, mut tx) = fixture();
    let before = coins.clone();
    let cb = reward(BLOCK_SUBSIDY);
    let root = merkle_root(NET, &[&cb, &tx]).unwrap();
    tx[90] ^= 1;
    let body = [&2u32.to_be_bytes()[..], &cb, &tx].concat();
    let result = apply_body(NET, 101, root, &body, &mut coins);
    assert_eq!(result, Err(Error::Root));
    assert_eq!(coins, before);
    let bad = Error::Transfer(TransferError::InvalidSignature);
    assert_eq!(apply(&[&cb, &tx], &mut coins), Err(bad));
    assert_eq!(coins, before);
}
