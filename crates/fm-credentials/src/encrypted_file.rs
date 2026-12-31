//! An encrypted-file [`CredentialStore`] for headless hosts (task 0522).
//!
//! One file (`credentials.enc`, owner-only) holds a JSON document. Every secret is sealed on its
//! own with XChaCha20-Poly1305 under a fresh random nonce, and the credential reference is bound
//! in as associated data, so a record cannot be swapped to another reference. The key comes from
//! a 32-byte key file or is derived from a passphrase with Argon2id and a per-file salt. A
//! sealed check record makes a wrong key fail on open instead of on the first lookup.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use argon2::Argon2;
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::codec;
use crate::error::CredentialError;
use crate::fallback::KeepsReferences;
use crate::ids::CredentialRef;
use crate::store::{
    CredentialStorageKind, CredentialStore, ResolvedCredential, StoreCredentialRequest,
};

const FORMAT_VERSION: u32 = 1;
const CHECK_AAD: &[u8] = b"procyon-credentials-check";
const CHECK_PLAINTEXT: &[u8] = b"procyon-credentials-v1";
const SALT_BYTES: usize = 16;
const NONCE_BYTES: usize = 24;

/// Where systemd puts a service's credentials, and the name the file key has there:
/// `LoadCredentialEncrypted=procyon-credentials-key:/etc/credstore.encrypted/procyon`.
const SERVICE_DIRECTORY_VARIABLE: &str = "CREDENTIALS_DIRECTORY";
const SERVICE_CREDENTIAL_NAME: &str = "procyon-credentials-key";

/// Environment variable naming a file with the base64 of 32 random bytes, the key of the
/// encrypted credential file (task 0522).
pub const KEY_FILE_VARIABLE: &str = "FM_CREDENTIALS_KEY_FILE";
/// Environment variable holding a passphrase the encrypted credential file's key is derived from.
pub const PASSPHRASE_VARIABLE: &str = "FM_CREDENTIALS_PASSPHRASE";
/// Environment variables holding a secret of this process, which no program it starts may inherit.
/// The systemd one only points at the key, which is as good as the key to a program run as us.
pub const SECRET_ENVIRONMENT_VARIABLES: [&str; 2] =
    [PASSPHRASE_VARIABLE, SERVICE_DIRECTORY_VARIABLE];
static HANDED_PASSPHRASE: std::sync::OnceLock<Zeroizing<String>> = std::sync::OnceLock::new();

/// Gives [`KeySource::from_environment`] a passphrase that a host took out of its environment.
pub fn hand_over_passphrase(passphrase: Zeroizing<String>) {
    // Set once at startup; a second call has nothing to add.
    let _ = HANDED_PASSPHRASE.set(passphrase);
}

/// Where the encryption key comes from.
pub enum KeySource {
    /// A raw 32-byte key, for example read from a key file.
    Key(Zeroizing<[u8; 32]>),
    /// A passphrase, stretched with Argon2id.
    Passphrase(Zeroizing<String>),
}

impl KeySource {
    /// Reads the encryption key from the environment, key file first.
    ///
    /// # Errors
    /// A key file is named but unreadable, too widely readable, or not a key.
    pub fn from_environment() -> Result<Option<Self>, String> {
        if let Ok(path) = std::env::var(KEY_FILE_VARIABLE) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                if let Ok(metadata) = std::fs::metadata(&path)
                    && metadata.permissions().mode() & 0o077 != 0
                {
                    return Err(format!(
                        "{KEY_FILE_VARIABLE} ({path}) is readable by other users; run chmod 600 on it"
                    ));
                }
            }
            let text =
                Zeroizing::new(std::fs::read_to_string(&path).map_err(|error| {
                    format!("{KEY_FILE_VARIABLE} ({path}) is unreadable: {error}")
                })?);
            return Self::from_key_file_text(&text)
                .map(Some)
                .map_err(|error| format!("{KEY_FILE_VARIABLE} ({path}): {error}"));
        }
        if let Some(passphrase) = HANDED_PASSPHRASE
            .get()
            .cloned()
            .or_else(|| std::env::var(PASSPHRASE_VARIABLE).ok().map(Zeroizing::new))
            .filter(|passphrase| !passphrase.is_empty())
        {
            return Ok(Some(Self::Passphrase(passphrase)));
        }
        Self::from_service_manager(std::env::var_os(SERVICE_DIRECTORY_VARIABLE).map(Into::into))
    }

    /// The key a service manager hands over: systemd decrypts a `systemd-creds` credential,
    /// bound to the machine's TPM or host key, into a directory only this service can read.
    fn from_service_manager(directory: Option<std::path::PathBuf>) -> Result<Option<Self>, String> {
        let Some(path) = directory.map(|directory| directory.join(SERVICE_CREDENTIAL_NAME)) else {
            return Ok(None);
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => Zeroizing::new(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        Self::from_key_file_text(&text)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Parses the base64 text of a key file (32 random bytes).
    pub fn from_key_file_text(text: &str) -> Result<Self, CredentialError> {
        let bytes =
            Zeroizing::new(STANDARD.decode(text.trim()).map_err(|_| {
                CredentialError::Backend("the key file is not valid base64".into())
            })?);
        let key = <[u8; 32]>::try_from(bytes.as_slice())
            .map_err(|_| CredentialError::Backend("the key file must hold 32 bytes".into()))?;
        Ok(Self::Key(Zeroizing::new(key)))
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Document {
    version: u32,
    /// Argon2id salt, base64; used only when the key comes from a passphrase.
    salt: String,
    check: Option<Sealed>,
    records: BTreeMap<String, Sealed>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Sealed {
    nonce: String,
    ciphertext: String,
}

/// Credentials kept in one encrypted, owner-only file.
pub struct EncryptedFileCredentialStore {
    path: PathBuf,
    cipher: XChaCha20Poly1305,
    document: Mutex<Document>,
    /// Held for the store's lifetime so a second process cannot overwrite this one's writes.
    _lock: std::fs::File,
}

fn backend(message: &str) -> CredentialError {
    CredentialError::Backend(message.to_owned())
}

/// Takes an exclusive advisory lock beside the credential file, so two processes sharing a data
/// folder cannot silently overwrite each other's records (the whole file is rewritten on every
/// change). A second opener gets an error naming the cause.
fn lock_exclusively(path: &Path) -> Result<std::fs::File, CredentialError> {
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|_| backend("the credentials lock file could not be created"))?;
    file.try_lock().map_err(|_| {
        backend(
            "another process is using this credentials file; stop it or use another data folder",
        )
    })?;
    Ok(file)
}

impl EncryptedFileCredentialStore {
    /// Opens the store at `path`, creating it on the first write. Fails when the file exists but
    /// the key does not open it.
    pub fn open(path: impl Into<PathBuf>, key: KeySource) -> Result<Self, CredentialError> {
        let path = path.into();
        let lock = lock_exclusively(&path)?;
        let mut document = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Document>(&bytes)
                .map_err(|_| backend("the credentials file is damaged"))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Document::default(),
            Err(_) => return Err(backend("the credentials file could not be read")),
        };
        if document.version > FORMAT_VERSION {
            return Err(backend("the credentials file is from a newer version"));
        }
        if document.salt.is_empty() {
            document.version = FORMAT_VERSION;
            document.salt = STANDARD.encode(crate::random::random_bytes::<SALT_BYTES>());
        }
        let mut key_bytes = match key {
            KeySource::Key(key) => key,
            KeySource::Passphrase(passphrase) => {
                let salt = STANDARD
                    .decode(&document.salt)
                    .map_err(|_| backend("the credentials file is damaged"))?;
                let mut derived = Zeroizing::new([0u8; 32]);
                Argon2::default()
                    .hash_password_into(passphrase.as_bytes(), &salt, derived.as_mut())
                    .map_err(|_| backend("the passphrase could not be processed"))?;
                derived
            }
        };
        let cipher = XChaCha20Poly1305::new_from_slice(key_bytes.as_ref())
            .map_err(|_| backend("the key has the wrong length"))?;
        key_bytes.zeroize();
        let store = Self {
            path,
            cipher,
            document: Mutex::new(document),
            _lock: lock,
        };
        store.verify_or_seed_check()?;
        Ok(store)
    }

    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Sealed, CredentialError> {
        let nonce = crate::random::random_bytes::<NONCE_BYTES>();
        let ciphertext = self
            .cipher
            .encrypt(
                &XNonce::try_from(nonce.as_slice())
                    .map_err(|_| backend("the credentials file is damaged"))?,
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| backend("a credential could not be encrypted"))?;
        Ok(Sealed {
            nonce: STANDARD.encode(nonce),
            ciphertext: STANDARD.encode(ciphertext),
        })
    }

    fn open_sealed(
        &self,
        sealed: &Sealed,
        aad: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CredentialError> {
        let nonce = STANDARD
            .decode(&sealed.nonce)
            .ok()
            .filter(|nonce| nonce.len() == NONCE_BYTES)
            .ok_or_else(|| backend("the credentials file is damaged"))?;
        let ciphertext = STANDARD
            .decode(&sealed.ciphertext)
            .map_err(|_| backend("the credentials file is damaged"))?;
        self.cipher
            .decrypt(
                &XNonce::try_from(nonce.as_slice())
                    .map_err(|_| backend("the credentials file is damaged"))?,
                Payload {
                    msg: &ciphertext,
                    aad,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| backend("the credentials key does not open this file"))
    }

    fn verify_or_seed_check(&self) -> Result<(), CredentialError> {
        let mut document = self.document.lock().unwrap_or_else(|e| e.into_inner());
        match document.check.clone() {
            Some(check) => {
                let opened = self.open_sealed(&check, CHECK_AAD)?;
                if opened.as_slice() != CHECK_PLAINTEXT {
                    return Err(backend("the credentials key does not open this file"));
                }
                Ok(())
            }
            None if document.records.is_empty() => {
                document.check = Some(self.seal(CHECK_PLAINTEXT, CHECK_AAD)?);
                Ok(())
            }
            None => Err(backend("the credentials file is damaged")),
        }
    }

    fn save(&self, document: &Document) -> Result<(), CredentialError> {
        let bytes = serde_json::to_vec_pretty(document)
            .map_err(|_| backend("the credentials file could not be written"))?;
        write_private_atomically(&self.path, &bytes)
            .map_err(|_| backend("the credentials file could not be written"))
    }
}

/// Writes `bytes` to a sibling temporary file readable by the owner only, then renames it over
/// `path`, so a crash never leaves a half-written store.
fn write_private_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("enc.tmp");
    // A stale file could carry looser permissions; start from nothing.
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    {
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&temporary, path)
}

impl EncryptedFileCredentialStore {
    fn put(
        &self,
        reference: CredentialRef,
        request: &StoreCredentialRequest,
    ) -> Result<(), CredentialError> {
        let id = reference.to_string();
        let plaintext = Zeroizing::new(codec::encode(&request.secret));
        let sealed = self.seal(&plaintext, id.as_bytes())?;
        let mut document = self.document.lock().unwrap_or_else(|e| e.into_inner());
        let before = document.records.insert(id.clone(), sealed);
        if let Err(error) = self.save(&document) {
            match before {
                Some(before) => document.records.insert(id, before),
                None => document.records.remove(&id),
            };
            return Err(error);
        }
        Ok(())
    }
}

#[async_trait]
impl KeepsReferences for EncryptedFileCredentialStore {
    async fn store_as(
        &self,
        reference: CredentialRef,
        request: StoreCredentialRequest,
    ) -> Result<(), CredentialError> {
        self.put(reference, &request)
    }
}

#[async_trait]
impl CredentialStore for EncryptedFileCredentialStore {
    fn storage_kind(&self) -> CredentialStorageKind {
        CredentialStorageKind::EncryptedFile
    }

    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError> {
        let reference = CredentialRef::new();
        self.put(reference, &request)?;
        Ok(reference)
    }

    async fn resolve(
        &self,
        reference: &CredentialRef,
    ) -> Result<ResolvedCredential, CredentialError> {
        let id = reference.to_string();
        let sealed = self
            .document
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .records
            .get(&id)
            .cloned()
            .ok_or(CredentialError::NotFound {
                reference: *reference,
            })?;
        let plaintext = self.open_sealed(&sealed, id.as_bytes())?;
        Ok(ResolvedCredential {
            secret: codec::decode(&plaintext)?,
        })
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        let id = reference.to_string();
        let mut document = self.document.lock().unwrap_or_else(|e| e.into_inner());
        let Some(removed) = document.records.remove(&id) else {
            return Err(CredentialError::NotFound {
                reference: *reference,
            });
        };
        if let Err(error) = self.save(&document) {
            document.records.insert(id, removed);
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::SecretMaterial;

    fn key(byte: u8) -> KeySource {
        KeySource::Key(Zeroizing::new([byte; 32]))
    }

    fn passphrase(text: &str) -> KeySource {
        KeySource::Passphrase(Zeroizing::new(text.to_owned()))
    }

    #[tokio::test]
    async fn round_trips_across_a_reopen_and_deletes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.enc");
        let store = EncryptedFileCredentialStore::open(&path, key(7)).unwrap();
        let reference = store
            .store(StoreCredentialRequest::new(
                "Procyon: nas",
                SecretMaterial::password("hunter2"),
            ))
            .await
            .unwrap();
        drop(store);

        let reopened = EncryptedFileCredentialStore::open(&path, key(7)).unwrap();
        assert_eq!(
            reopened.resolve(&reference).await.unwrap().secret,
            SecretMaterial::password("hunter2")
        );
        reopened.delete(&reference).await.unwrap();
        assert!(matches!(
            reopened.resolve(&reference).await,
            Err(CredentialError::NotFound { .. })
        ));
        assert_eq!(
            reopened.storage_kind(),
            CredentialStorageKind::EncryptedFile
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_second_process_cannot_open_a_file_that_is_in_use() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.enc");
        let first = EncryptedFileCredentialStore::open(&path, key(7)).unwrap();

        let second = EncryptedFileCredentialStore::open(&path, key(7));

        assert!(
            matches!(second, Err(CredentialError::Backend(message)) if message.contains("another process"))
        );
        drop(first);
        assert!(EncryptedFileCredentialStore::open(&path, key(7)).is_ok());
    }

    #[tokio::test]
    async fn a_wrong_key_fails_on_open_and_the_file_never_holds_plaintext() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.enc");
        let store = EncryptedFileCredentialStore::open(&path, key(1)).unwrap();
        store
            .store(StoreCredentialRequest::new(
                "x",
                SecretMaterial::password("super-secret-password"),
            ))
            .await
            .unwrap();
        drop(store);
        let error = EncryptedFileCredentialStore::open(&path, key(2)).err();
        assert!(
            matches!(&error, Some(CredentialError::Backend(message)) if !message.contains("another process")),
            "the wrong key, not the lock, must be the reason: {error:?}"
        );
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("super-secret-password"));
    }

    #[tokio::test]
    async fn a_passphrase_opens_the_file_only_with_the_same_passphrase() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.enc");
        let store = EncryptedFileCredentialStore::open(&path, passphrase("correct horse")).unwrap();
        let reference = store
            .store(StoreCredentialRequest::new(
                "x",
                SecretMaterial::password("pw"),
            ))
            .await
            .unwrap();
        drop(store);
        assert!(EncryptedFileCredentialStore::open(&path, passphrase("wrong")).is_err());
        let again = EncryptedFileCredentialStore::open(&path, passphrase("correct horse")).unwrap();
        assert_eq!(
            again.resolve(&reference).await.unwrap().secret,
            SecretMaterial::password("pw")
        );
    }

    #[tokio::test]
    async fn a_record_swapped_to_another_reference_does_not_open() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.enc");
        let store = EncryptedFileCredentialStore::open(&path, key(3)).unwrap();
        let first = store
            .store(StoreCredentialRequest::new(
                "a",
                SecretMaterial::password("one"),
            ))
            .await
            .unwrap();
        let second = store
            .store(StoreCredentialRequest::new(
                "b",
                SecretMaterial::password("two"),
            ))
            .await
            .unwrap();
        {
            let mut document = store.document.lock().unwrap();
            let sealed = document.records[&first.to_string()].clone();
            document.records.insert(second.to_string(), sealed);
        }
        assert!(store.resolve(&second).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.enc");
        let store = EncryptedFileCredentialStore::open(&path, key(4)).unwrap();
        store
            .store(StoreCredentialRequest::new(
                "a",
                SecretMaterial::password("p"),
            ))
            .await
            .unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");
    }

    #[test]
    fn key_file_text_must_be_32_base64_bytes() {
        assert!(KeySource::from_key_file_text(&STANDARD.encode([9u8; 32])).is_ok());
        assert!(KeySource::from_key_file_text(&STANDARD.encode([9u8; 16])).is_err());
        assert!(KeySource::from_key_file_text("not base64!!").is_err());
    }

    #[test]
    fn a_service_managers_credential_is_the_key() {
        let directory = tempfile::tempdir().expect("temp dir");
        let from = || KeySource::from_service_manager(Some(directory.path().to_owned()));
        assert!(from().expect("none there").is_none());
        std::fs::write(
            directory.path().join(SERVICE_CREDENTIAL_NAME),
            STANDARD.encode([7_u8; 32]),
        )
        .expect("write");
        assert!(matches!(from(), Ok(Some(KeySource::Key(_)))));
        std::fs::write(directory.path().join(SERVICE_CREDENTIAL_NAME), "not a key").expect("write");
        assert!(from().is_err());
    }
}
