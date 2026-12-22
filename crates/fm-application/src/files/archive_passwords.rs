//! Archive passwords the person chose to remember (task 0498).
//!
//! A password is kept in the credential store (Keychain, Credential Manager, Secret Service or
//! the encrypted file) only when the person ticked "remember". A small index file maps the
//! archive's identity to the store's opaque reference; it holds no secret. The identity is the
//! archive's path, size and modification time, so an archive that changed (or was replaced by a
//! different file of the same name) asks again instead of trying an old password.
//!
//! Locks: one `Mutex` around the index, held only to read or replace it, never across a store
//! call.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::UNIX_EPOCH,
};

use fm_credentials::{CredentialRef, CredentialStore, SecretMaterial, StoreCredentialRequest};
use zeroize::Zeroizing;

use crate::ApplicationError;

const INDEX_FILE: &str = "archive-passwords.json";

/// Remembered archive passwords, backed by the credential store.
pub(crate) struct RememberedArchivePasswords {
    store: Arc<dyn CredentialStore>,
    index_path: PathBuf,
    index: Mutex<Option<BTreeMap<String, CredentialRef>>>,
}

/// The archive's identity: path, size and modification time. `None` when it cannot be read.
fn identity(archive: &Path) -> Option<String> {
    let metadata = std::fs::metadata(archive).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!(
        "{}|{}|{modified}",
        archive.to_string_lossy(),
        metadata.len()
    ))
}

impl RememberedArchivePasswords {
    pub(crate) fn new(store: Arc<dyn CredentialStore>, settings_directory: &Path) -> Self {
        Self {
            store,
            index_path: settings_directory.join(INDEX_FILE),
            index: Mutex::new(None),
        }
    }

    /// The index, read from disk on first use. A missing or unreadable file is an empty index.
    fn snapshot(&self) -> BTreeMap<String, CredentialRef> {
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        index
            .get_or_insert_with(|| {
                std::fs::read(&self.index_path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default()
            })
            .clone()
    }

    fn replace(&self, next: BTreeMap<String, CredentialRef>) -> Result<(), ApplicationError> {
        let bytes = serde_json::to_vec_pretty(&next).map_err(|_| ApplicationError::Internal)?;
        if let Some(parent) = self.index_path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| ApplicationError::Internal)?;
        }
        let temporary = self.index_path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes).map_err(|_| ApplicationError::Internal)?;
        std::fs::rename(&temporary, &self.index_path).map_err(|_| ApplicationError::Internal)?;
        *self.index.lock().unwrap_or_else(PoisonError::into_inner) = Some(next);
        Ok(())
    }

    /// Keeps `password` for `archive` in the credential store.
    ///
    /// # Errors
    /// `InvalidRequest` when the archive cannot be inspected; `Internal` when the store or the
    /// index cannot be written.
    pub(crate) async fn remember(
        &self,
        archive: &Path,
        password: &str,
    ) -> Result<(), ApplicationError> {
        let key = identity(archive).ok_or_else(|| {
            ApplicationError::InvalidRequest("the archive cannot be inspected".to_owned())
        })?;
        let reference = self
            .store
            .store(StoreCredentialRequest::new(
                "Procyon archive password",
                SecretMaterial::password(password),
            ))
            .await
            .map_err(|_| ApplicationError::Internal)?;
        let mut next = self.snapshot();
        let previous = next.insert(key, reference);
        self.replace(next)?;
        if let Some(previous) = previous {
            let _ = self.store.delete(&previous).await;
        }
        Ok(())
    }

    /// The remembered password for `archive`, when it is still the same file.
    pub(crate) async fn recall(&self, archive: &Path) -> Option<Zeroizing<String>> {
        let reference = *self.snapshot().get(&identity(archive)?)?;
        match self.store.resolve(&reference).await.ok()?.secret {
            SecretMaterial::Password { password } => Some(password),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_credentials::InMemoryCredentialStore;

    fn memory(directory: &Path) -> RememberedArchivePasswords {
        RememberedArchivePasswords::new(Arc::new(InMemoryCredentialStore::new()), directory)
    }

    #[tokio::test]
    async fn a_remembered_password_comes_back_for_the_same_file_only() {
        let root = tempfile::tempdir().expect("root");
        let archive = root.path().join("a.7z");
        std::fs::write(&archive, b"one").expect("archive");
        let passwords = memory(root.path());

        passwords
            .remember(&archive, "hunter2")
            .await
            .expect("remember");
        assert_eq!(
            passwords
                .recall(&archive)
                .await
                .as_deref()
                .map(String::as_str),
            Some("hunter2")
        );

        // A different size is a different archive: nothing is offered.
        std::fs::write(&archive, b"changed contents").expect("rewrite");
        assert!(passwords.recall(&archive).await.is_none());
    }

    #[tokio::test]
    async fn the_index_survives_a_restart_and_holds_no_secret() {
        let root = tempfile::tempdir().expect("root");
        let archive = root.path().join("a.zip");
        std::fs::write(&archive, b"zip").expect("archive");
        let store: Arc<dyn CredentialStore> = Arc::new(InMemoryCredentialStore::new());
        RememberedArchivePasswords::new(Arc::clone(&store), root.path())
            .remember(&archive, "s3cret-value")
            .await
            .expect("remember");

        let index = std::fs::read_to_string(root.path().join(INDEX_FILE)).expect("index file");
        assert!(!index.contains("s3cret-value"), "{index}");

        let restarted = RememberedArchivePasswords::new(store, root.path());
        assert_eq!(
            restarted
                .recall(&archive)
                .await
                .as_deref()
                .map(String::as_str),
            Some("s3cret-value")
        );
    }

    #[tokio::test]
    async fn remembering_again_replaces_the_old_password() {
        let root = tempfile::tempdir().expect("root");
        let archive = root.path().join("a.zip");
        std::fs::write(&archive, b"zip").expect("archive");
        let passwords = memory(root.path());

        passwords.remember(&archive, "old").await.expect("remember");
        passwords.remember(&archive, "new").await.expect("replace");
        assert_eq!(
            passwords
                .recall(&archive)
                .await
                .as_deref()
                .map(String::as_str),
            Some("new")
        );
    }

    #[tokio::test]
    async fn an_archive_that_cannot_be_inspected_is_refused() {
        let root = tempfile::tempdir().expect("root");
        let passwords = memory(root.path());
        assert!(
            passwords
                .remember(&root.path().join("missing.zip"), "x")
                .await
                .is_err()
        );
    }
}
