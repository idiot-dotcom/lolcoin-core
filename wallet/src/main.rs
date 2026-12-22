#![forbid(unsafe_code)]

use lolcoin_address::{decode, encode};
use std::fmt::Write;

fn public_key(text: &str) -> Result<[u8; 32], &'static str> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected 64 hexadecimal characters");
    }
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| "invalid hex")?;
    }
    Ok(key)
}

fn main() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, text] if cmd == "encode" => println!("{}", encode(&public_key(text)?)?),
        [cmd, text] if cmd == "decode" => {
            let mut hex = String::new();
            for byte in decode(text)? {
                write!(&mut hex, "{byte:02x}").expect("string write");
            }
            println!("{hex}");
        }
        _ => return Err("encode PUBLIC_KEY_HEX | decode DEVNET_ADDRESS"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bech32::{Bech32m, Hrp};

    #[test]
    fn closed_address_only() {
        let key =
            public_key("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap();
        let address = encode(&key).unwrap();
        assert_eq!(decode(&address), Ok(key));
        assert_eq!(decode(&address.to_uppercase()), Ok(key));
        assert!(decode(&address.replacen('l', "L", 1)).is_err());
        let other = Hrp::parse("other").unwrap();
        let same = Hrp::parse("loldev").unwrap();
        assert!(decode(&bech32::encode::<Bech32m>(other, &key).unwrap()).is_err());
        assert!(decode(&bech32::encode::<bech32::Bech32>(same, &key).unwrap()).is_err());
        assert!(decode(&bech32::encode::<Bech32m>(same, &key[..31]).unwrap()).is_err());
        assert!(encode(&[0; 32]).is_err());
    }
}
