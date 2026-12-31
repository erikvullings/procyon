//! A Linux Secret Service [`CredentialStore`] (task 0522): GNOME Keyring, KWallet (5.97 and
//! later) and KeePassXC through the freedesktop Secret Service D-Bus API, using the pure-Rust
//! `oo7` client. Each credential is one item with the attributes `application = procyon` and
//! `id = <credential id>`, labelled `Procyon: <label>`; unlocking is the service's own prompt.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use oo7::Keyring;
use zeroize::Zeroizing;

use crate::codec;
use crate::error::CredentialError;
use crate::fallback::{FallbackStore, KeepsReferences};
use crate::ids::CredentialRef;
use crate::store::{
    CredentialStorageKind, CredentialStore, ResolvedCredential, StoreCredentialRequest,
};

const APPLICATION: &str = "procyon";

/// Credentials kept in the desktop's Secret Service.
pub struct SecretServiceCredentialStore {
    keyring: Keyring,
}

fn unavailable(error: &oo7::Error) -> CredentialError {
    // oo7 errors name the D-Bus failure, never secret content.
    CredentialError::Unavailable(error.to_string())
}

impl SecretServiceCredentialStore {
    /// Connects to the Secret Service. Fails when none is running, so the caller can fall back
    /// to another store and warn.
    pub async fn connect() -> Result<Self, CredentialError> {
        let keyring = Keyring::new().await.map_err(|error| unavailable(&error))?;
        Ok(Self { keyring })
    }

    fn attributes(reference: &CredentialRef) -> [(&'static str, String); 2] {
        [
            ("application", APPLICATION.to_owned()),
            ("id", reference.to_string()),
        ]
    }
}

#[async_trait]
impl KeepsReferences for SecretServiceCredentialStore {
    async fn store_as(
        &self,
        reference: CredentialRef,
        request: StoreCredentialRequest,
    ) -> Result<(), CredentialError> {
        let blob = Zeroizing::new(codec::encode(&request.secret));
        self.keyring
            .create_item(
                &format!("Procyon: {}", request.label),
                &Self::attributes(&reference),
                oo7::Secret::blob(blob.as_slice()),
                true,
            )
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))?;
        Ok(())
    }
}

#[async_trait]
impl CredentialStore for SecretServiceCredentialStore {
    fn storage_kind(&self) -> CredentialStorageKind {
        CredentialStorageKind::SecretService
    }

    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError> {
        let reference = CredentialRef::new();
        self.store_as(reference, request).await?;
        Ok(reference)
    }

    async fn resolve(
        &self,
        reference: &CredentialRef,
    ) -> Result<ResolvedCredential, CredentialError> {
        let items = self
            .keyring
            .search_items(&Self::attributes(reference))
            .await
            .map_err(|error| unavailable(&error))?;
        let item = items.first().ok_or(CredentialError::NotFound {
            reference: *reference,
        })?;
        let secret = item
            .secret()
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))?;
        Ok(ResolvedCredential {
            secret: codec::decode(secret.as_bytes())?,
        })
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        let items = self
            .keyring
            .search_items(&Self::attributes(reference))
            .await
            .map_err(|error| unavailable(&error))?;
        if items.is_empty() {
            return Err(CredentialError::NotFound {
                reference: *reference,
            });
        }
        self.keyring
            .delete(&Self::attributes(reference))
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))
    }
}

/// The Secret Service, connected on first use; memory, with a warning, while none is running
/// (task 0522).
#[must_use]
pub fn secret_service_or_session() -> FallbackStore {
    FallbackStore::new(
        CredentialStorageKind::SecretService,
        Box::new(|| {
            Box::pin(async {
                let store = SecretServiceCredentialStore::connect().await?;
                Ok(Arc::new(store) as Arc<dyn KeepsReferences>)
            })
        }),
    )
}

/// A keyring that answered but could not give the key is a failure, not an absent keyring.
fn not_unavailable(error: CredentialError) -> CredentialError {
    match error {
        CredentialError::Unavailable(reason) => CredentialError::Backend(reason),
        other => other,
    }
}

/// An encrypted credential file whose key is kept in the Secret Service (headless hosts such as
/// `fm-server` on a Linux machine with a keyring session), with memory standing in while there
/// is no Secret Service (task 0522). `key_reference_file` remembers which keyring item holds the
/// file's key.
#[must_use]
pub fn secret_service_keyed_file(file: PathBuf, key_reference_file: PathBuf) -> FallbackStore {
    FallbackStore::new(
        CredentialStorageKind::EncryptedFile,
        Box::new(move || {
            let (file, key_reference_file) = (file.clone(), key_reference_file.clone());
            Box::pin(async move {
                let keyring = SecretServiceCredentialStore::connect().await?;
                let key = crate::keyring_key::key_from_keyring(&keyring, &key_reference_file)
                    .await
                    .map_err(not_unavailable)?;
                let store = crate::EncryptedFileCredentialStore::open(&file, key)?;
                Ok(Arc::new(store) as Arc<dyn KeepsReferences>)
            })
        }),
    )
}
