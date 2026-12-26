//! Encrypted file names and directory paths (AES-SIV).

use aes_siv::{KeyInit, siv::Aes256Siv};
use data_encoding::{BASE32, BASE64URL};
use sha1::{Digest, Sha1};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::{VaultError, keys::MasterKeys};

/// Extension of an encrypted node.
pub const SUFFIX: &str = ".c9r";

/// RFC 5297 takes the MAC half first, so the key is `macKey || encKey`.
fn cipher(keys: &MasterKeys) -> Aes256Siv {
    let mut key = Zeroizing::new([0; 64]);
    key[..32].copy_from_slice(keys.mac());
    key[32..].copy_from_slice(keys.enc());
    Aes256Siv::new(&(*key).into())
}

fn seal(keys: &MasterKeys, associated: &[&[u8]], plaintext: &[u8]) -> Vec<u8> {
    // Fails only for more than 126 associated items; there is at most one.
    cipher(keys)
        .encrypt(associated, plaintext)
        .unwrap_or_default()
}

/// The `….c9r` name of `name` inside the directory `directory_id`.
#[must_use]
pub fn encrypt(keys: &MasterKeys, directory_id: &str, name: &str) -> String {
    let normalized: String = name.nfc().collect();
    let sealed = seal(keys, &[directory_id.as_bytes()], normalized.as_bytes());
    format!("{}{SUFFIX}", BASE64URL.encode(&sealed))
}

/// The name stored as `encrypted` inside the directory `directory_id`.
pub fn decrypt(
    keys: &MasterKeys,
    directory_id: &str,
    encrypted: &str,
) -> Result<String, VaultError> {
    let damaged = || VaultError::Damaged("file name");
    let encoded = encrypted.strip_suffix(SUFFIX).ok_or_else(damaged)?;
    let sealed = BASE64URL
        .decode(encoded.as_bytes())
        .map_err(|_| damaged())?;
    let plain = cipher(keys)
        .decrypt([directory_id.as_bytes()], &sealed)
        .map_err(|_| damaged())?;
    String::from_utf8(plain).map_err(|_| damaged())
}

/// Where the content of a directory lives: `d/<first>/<second>`.
#[must_use]
pub fn directory_path(keys: &MasterKeys, directory_id: &str) -> (String, String) {
    let sealed = seal(keys, &[], directory_id.as_bytes());
    let mut hash = BASE32.encode(&Sha1::digest(sealed));
    let rest = hash.split_off(2);
    (hash, rest)
}

/// The `.c9s` folder name standing for a long encrypted name.
#[must_use]
pub fn shortened(long: &str) -> String {
    format!("{}.c9s", BASE64URL.encode(&Sha1::digest(long.as_bytes())))
}
