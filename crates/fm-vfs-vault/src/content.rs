//! File content: a 68-byte header carrying the file's key, then AES-GCM chunks.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use zeroize::Zeroizing;

use crate::{VaultError, keys::MasterKeys};

/// Bytes of a file header.
pub const HEADER_LEN: usize = 68;
/// Cleartext bytes in a full chunk.
pub const CHUNK_LEN: usize = 32 * 1024;
const NONCE_LEN: usize = 12;
const OVERHEAD: usize = NONCE_LEN + 16;
/// Ciphertext bytes of a full chunk.
pub const SEALED_CHUNK_LEN: usize = CHUNK_LEN + OVERHEAD;

/// The key of one file's content, wiped on drop.
pub struct FileKey(Zeroizing<[u8; 32]>);

impl FileKey {
    /// Wraps a content key.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }
}

/// An opened header: what every chunk of the file is bound to.
pub struct Header {
    /// The header's nonce.
    pub nonce: [u8; NONCE_LEN],
    /// The content key.
    pub key: FileKey,
}

fn gcm(key: &[u8]) -> Aes256Gcm {
    match Aes256Gcm::new_from_slice(key) {
        Ok(cipher) => cipher,
        Err(_) => unreachable!("AES-256 keys here are always 32 bytes"),
    }
}

fn seal(key: &[u8], nonce: &[u8; NONCE_LEN], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut sealed = nonce.to_vec();
    let payload = Payload {
        msg: plaintext,
        aad,
    };
    match gcm(key).encrypt(&Nonce::from(*nonce), payload) {
        Ok(ciphertext) => sealed.extend(ciphertext),
        Err(_) => unreachable!("a chunk is far below the AES-GCM length limit"),
    }
    sealed
}

fn open(key: &[u8], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, msg) = sealed.split_first_chunk::<NONCE_LEN>()?;
    gcm(key)
        .decrypt(&Nonce::from(*nonce), Payload { msg, aad })
        .ok()
}

/// The header of a file whose content key is `key`.
#[must_use]
pub fn encrypt_header(
    keys: &MasterKeys,
    nonce: &[u8; NONCE_LEN],
    key: &FileKey,
) -> [u8; HEADER_LEN] {
    let mut payload = Zeroizing::new([0xff; 40]);
    payload[8..].copy_from_slice(key.0.as_ref());
    let mut header = [0; HEADER_LEN];
    header.copy_from_slice(&seal(keys.enc(), nonce, &[], payload.as_ref()));
    header
}

/// Opens a header, checking its authentication tag.
pub fn decrypt_header(keys: &MasterKeys, header: &[u8]) -> Result<Header, VaultError> {
    let damaged = || VaultError::Damaged("file header");
    if header.len() != HEADER_LEN {
        return Err(damaged());
    }
    let payload = Zeroizing::new(open(keys.enc(), &[], header).ok_or_else(damaged)?);
    let mut nonce = [0; NONCE_LEN];
    nonce.copy_from_slice(&header[..NONCE_LEN]);
    let mut key = [0; 32];
    key.copy_from_slice(payload.get(8..40).ok_or_else(damaged)?);
    Ok(Header {
        nonce,
        key: FileKey::from_bytes(key),
    })
}

/// A chunk is bound to its position and to the file's header.
fn chunk_aad(number: u64, header_nonce: &[u8; NONCE_LEN]) -> [u8; 8 + NONCE_LEN] {
    let mut aad = [0; 8 + NONCE_LEN];
    aad[..8].copy_from_slice(&number.to_be_bytes());
    aad[8..].copy_from_slice(header_nonce);
    aad
}

/// Seals one chunk of at most [`CHUNK_LEN`] bytes.
#[must_use]
pub fn encrypt_chunk(
    key: &FileKey,
    nonce: &[u8; NONCE_LEN],
    number: u64,
    header_nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
) -> Vec<u8> {
    seal(
        key.0.as_ref(),
        nonce,
        &chunk_aad(number, header_nonce),
        plaintext,
    )
}

/// Opens one sealed chunk, refusing a moved or altered one.
pub fn decrypt_chunk(
    key: &FileKey,
    number: u64,
    header_nonce: &[u8; NONCE_LEN],
    sealed: &[u8],
) -> Result<Vec<u8>, VaultError> {
    open(key.0.as_ref(), &chunk_aad(number, header_nonce), sealed)
        .ok_or(VaultError::Damaged("file content"))
}

/// The length of the content of a file of `ciphertext` bytes; `None` when no file has that length.
#[must_use]
pub fn cleartext_size(ciphertext: u64) -> Option<u64> {
    let body = ciphertext.checked_sub(HEADER_LEN as u64)?;
    let (full, rest) = (
        body / SEALED_CHUNK_LEN as u64,
        body % SEALED_CHUNK_LEN as u64,
    );
    let tail = match rest {
        0 => 0,
        rest => rest.checked_sub(OVERHEAD as u64)?,
    };
    Some(full * CHUNK_LEN as u64 + tail)
}
