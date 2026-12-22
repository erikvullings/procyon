//! The encrypted credential file's key, kept in an OS keyring (task 0522).
//!
//! On a headless host that still has a keyring (a Secret Service session on Linux), the 32-byte
//! key of `credentials.enc` lives in that keyring instead of in a key file or passphrase. The
//! keyring hands out opaque references, so the reference (not secret) is kept in a small file
//! beside the credential file. Losing that file never silently makes a fresh key: the
//! credential file then fails to open with the wrong key, which the host reports.

use std::path::Path;
use std::str::FromStr as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zeroize::Zeroizing;

use crate::encrypted_file::KeySource;
use crate::error::CredentialError;
use crate::ids::CredentialRef;
use crate::secret::SecretMaterial;
use crate::store::{CredentialStore, StoreCredentialRequest};

/// Returns the file key held in `keyring`, creating and storing a random one the first time.
/// `reference_file` remembers which keyring item holds it.
pub async fn key_from_keyring(
    keyring: &dyn CredentialStore,
    reference_file: &Path,
) -> Result<KeySource, CredentialError> {
    match std::fs::read_to_string(reference_file) {
        Ok(text) => {
            let reference = CredentialRef::from_str(text.trim()).map_err(|_| {
                CredentialError::Backend(format!(
                    "{} does not hold a keyring reference",
                    reference_file.display()
                ))
            })?;
            let resolved = keyring.resolve(&reference).await?;
            let SecretMaterial::Password { password } = resolved.secret else {
                return Err(CredentialError::Backend(
                    "the keyring item holding the credential key is not a key".into(),
                ));
            };
            KeySource::from_key_file_text(&password)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let key = Zeroizing::new(STANDARD.encode(crate::random::random_bytes::<32>()));
            let reference = keyring
                .store(StoreCredentialRequest::new(
                    "credential file key",
                    SecretMaterial::password(key.as_str()),
                ))
                .await?;
            match publish_reference(reference_file, &reference.to_string()) {
                Ok(()) => KeySource::from_key_file_text(&key),
                Err(error) => {
                    // Without the reference the key could never be found again: leave no orphan.
                    let _ = keyring.delete(&reference).await;
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        // Another first start won; its key is the one to use.
                        return Box::pin(key_from_keyring(keyring, reference_file)).await;
                    }
                    Err(CredentialError::Backend(format!(
                        "{} could not be written: {error}",
                        reference_file.display()
                    )))
                }
            }
        }
        Err(error) => Err(CredentialError::Backend(format!(
            "{} could not be read: {error}",
            reference_file.display()
        ))),
    }
}

/// Creates `path` with `text` in one step: never half written, and never over a reference that
/// appeared meanwhile (`AlreadyExists`).
fn publish_reference(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let temporary = std::path::PathBuf::from(temporary);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| match std::fs::hard_link(&temporary, path) {
            // A file system without hard links still gets an atomic, if unguarded, rename.
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                std::fs::rename(&temporary, path)
            }
            linked => linked,
        });
    let _ = std::fs::remove_file(&temporary);
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EncryptedFileCredentialStore;
    use crate::memory::InMemoryCredentialStore;

    #[tokio::test]
    async fn the_first_call_creates_a_key_and_later_calls_return_the_same_one() {
        let dir = tempfile::tempdir().expect("dir");
        let keyring = InMemoryCredentialStore::new();
        let reference_file = dir.path().join("credentials.key-ref");
        let file = dir.path().join("credentials.enc");

        let first = key_from_keyring(&keyring, &reference_file)
            .await
            .expect("created");
        let store = EncryptedFileCredentialStore::open(&file, first).expect("opens");
        let reference = store
            .store(StoreCredentialRequest::new(
                "host",
                SecretMaterial::password("hunter2"),
            ))
            .await
            .expect("stored");
        drop(store);

        let second = key_from_keyring(&keyring, &reference_file)
            .await
            .expect("found");
        let reopened = EncryptedFileCredentialStore::open(&file, second).expect("same key");
        assert!(reopened.resolve(&reference).await.is_ok());
        assert!(
            !std::fs::read_to_string(&reference_file)
                .expect("reference")
                .contains("hunter2")
        );
    }

    #[tokio::test]
    async fn a_keyring_that_lost_the_item_is_an_error_not_a_new_key() {
        let dir = tempfile::tempdir().expect("dir");
        let reference_file = dir.path().join("credentials.key-ref");
        key_from_keyring(&InMemoryCredentialStore::new(), &reference_file)
            .await
            .expect("created");

        let other_keyring = InMemoryCredentialStore::new();
        let result = key_from_keyring(&other_keyring, &reference_file).await;

        assert!(matches!(result, Err(CredentialError::NotFound { .. })));
    }

    #[tokio::test]
    async fn a_reference_file_that_cannot_be_written_is_an_error() {
        let dir = tempfile::tempdir().expect("dir");
        let keyring = InMemoryCredentialStore::new();
        let missing_folder = dir.path().join("missing/credentials.key-ref");

        let result = key_from_keyring(&keyring, &missing_folder).await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn a_garbled_reference_file_is_refused() {
        let dir = tempfile::tempdir().expect("dir");
        let reference_file = dir.path().join("credentials.key-ref");
        std::fs::write(&reference_file, "not a uuid").expect("fixture");

        let result = key_from_keyring(&InMemoryCredentialStore::new(), &reference_file).await;

        assert!(matches!(result, Err(CredentialError::Backend(_))));
    }
}
