//! Encrypted Devnet v2 seed. The file version fixes the KDF, domain and path.
//! Only a single child signing key survives startup in spending mode.
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ed25519_dalek::SigningKey;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"LOLDEV01";
const SIZE: usize = 8 + 16 + 24 + 32 + 16;
const INVALID: &str = "invalid Devnet wallet or password";
type Secret = Zeroizing<Vec<u8>>;

fn password(pipe: bool, prompt: &str) -> Result<Zeroizing<String>, String> {
    if !pipe {
        return rpassword::prompt_password(prompt)
            .map(Zeroizing::new)
            .map_err(|_| "cannot read terminal password".into());
    }
    if io::stdin().is_terminal() {
        return Err("password pipe requires redirected input".into());
    }
    let mut line = Zeroizing::new(String::new());
    io::stdin()
        .lock()
        .take(1026)
        .read_line(&mut line)
        .map_err(|_| "password input failed")?;
    if line.pop() != Some('\n') {
        return Err("expected one password line".into());
    }
    if line.ends_with('\r') {
        line.pop();
    }
    Ok(line)
}

fn cipher(password: &str, salt: &[u8]) -> Result<XChaCha20Poly1305, String> {
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| "KDF parameters")?;
    let kdf = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    kdf.hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|_| "key derivation failed")?;
    Ok(XChaCha20Poly1305::new((&*key).into()))
}

fn save(path: &str, bytes: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "cannot create wallet, use a new file")?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "wallet write failed, do not use this file".into())
}

fn child(seed: &[u8], index: u32) -> SigningKey {
    let path = [0, index];
    let secret = Zeroizing::new(slip10_ed25519::derive_ed25519_private_key(seed, &path));
    SigningKey::from_bytes(&secret)
}

fn address(key: &SigningKey) -> Result<String, String> {
    lolcoin_address::encode(&key.verifying_key().to_bytes()).map_err(String::from)
}

fn create(path: &str, pipe: bool) -> Result<(), String> {
    let pass = password(pipe, "New password: ")?;
    if !(12..=1024).contains(&pass.len()) || pass.contains(['\r', '\n']) {
        return Err("use a strong password of 12 to 1024 bytes".into());
    }
    if pass != password(pipe, "Repeat password: ")? {
        return Err("passwords differ".into());
    }
    let mut header = [0u8; 48];
    header[..8].copy_from_slice(MAGIC);
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut header[8..]).map_err(|_| "OS randomness unavailable")?;
    getrandom::fill(&mut *seed).map_err(|_| "OS randomness unavailable")?;
    let nonce = XNonce::try_from(&header[24..]).map_err(|_| INVALID)?;
    let payload = Payload {
        msg: seed.as_slice(),
        aad: &header,
    };
    let sealed = cipher(&pass, &header[8..24])?
        .encrypt(&nonce, payload)
        .map_err(|_| "encryption failed")?;
    let mut bytes = header.to_vec();
    bytes.extend(sealed);
    let first = address(&child(&seed[..], 0))?;
    save(path, &bytes)?;
    println!("address {first}");
    Ok(())
}

fn open(path: &str, pipe: bool) -> Result<(Secret, Vec<u8>), String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "cannot open wallet")?
        .take(SIZE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() != SIZE || !bytes.starts_with(MAGIC) {
        return Err(INVALID.into());
    }
    let nonce = XNonce::try_from(&bytes[24..48]).map_err(|_| INVALID)?;
    let payload = Payload {
        msg: &bytes[48..],
        aad: &bytes[..48],
    };
    let pass = password(pipe, "Wallet password: ")?;
    let plain = cipher(&pass, &bytes[8..24])?
        .decrypt(&nonce, payload)
        .map_err(|_| INVALID)?;
    Ok((Zeroizing::new(plain), bytes))
}

pub fn unlock(path: &str, index: &str, pipe: bool) -> Result<SigningKey, String> {
    let i = index
        .parse::<u32>()
        .ok()
        .filter(|i| *i < 1 << 31)
        .ok_or("expected index 0..2147483647")?;
    let (seed, _) = open(path, pipe)?;
    Ok(child(&seed, i))
}

pub fn command(args: &[String], pipe: bool) -> Result<(), String> {
    match args {
        [cmd, path] if cmd == "--wallet-create" => create(path, pipe),
        [cmd, path, index] if cmd == "--wallet-address" => {
            println!("address {}", address(&unlock(path, index, pipe)?)?);
            Ok(())
        }
        [cmd, path, dest] if matches!(cmd.as_str(), "--wallet-backup" | "--wallet-restore") => {
            let (seed, bytes) = open(path, pipe)?;
            let first = address(&child(&seed, 0))?;
            save(dest, &bytes)?;
            println!("address {first}");
            Ok(())
        }
        _ => Err("expected wallet create, address, backup or restore arguments".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slip10_ed25519_vector_one() {
        let seed: Vec<u8> = (0..16).collect();
        let public = child(&seed, 1).verifying_key().to_bytes();
        let expected = [
            0x19, 0x32, 0xa5, 0x27, 0x0f, 0x33, 0x5b, 0xed, 0x61, 0x7d, 0x5b, 0x93, 0x5c, 0x80,
            0xae, 0xdb, 0x1a, 0x35, 0xbd, 0x9f, 0xc1, 0xe3, 0x1a, 0xca, 0xfd, 0x53, 0x72, 0xc3,
            0x0f, 0x5c, 0x11, 0x87,
        ];
        assert_eq!(public, expected);
    }
}
