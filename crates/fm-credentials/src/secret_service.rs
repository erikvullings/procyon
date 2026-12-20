//! A Linux Secret Service [`CredentialStore`] (task 0522): GNOME Keyring, KWallet (5.97 and
//! later) and KeePassXC through the freedesktop Secret Service D-Bus API, using the pure-Rust
//! `oo7` client. Each credential is one item with the attributes `application = procyon` and
//! `id = <credential id>`, labelled `Procyon: <label>`; unlocking is the service's own prompt.

use async_trait::async_trait;
use oo7::Keyring;
use zeroize::Zeroizing;

use crate::codec;
use crate::error::CredentialError;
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
impl CredentialStore for SecretServiceCredentialStore {
    fn storage_kind(&self) -> CredentialStorageKind {
        CredentialStorageKind::SecretService
    }

    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError> {
        let reference = CredentialRef::new();
        let blob = Zeroizing::new(codec::encode(&request.secret));
        self.keyring
            .create_item(
                &format!("Procyon: {}", request.label),
                &Self::attributes(&reference),
                oo7::Secret::blob(blob.as_slice()),
                false,
            )
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))?;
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

/// Connects to the Secret Service on first use and, when none is running, keeps credentials in
/// memory for the session and warns once (task 0522). Hosts build their store synchronously at
/// startup, before the desktop session's keyring is known to be reachable.
pub struct SecretServiceOrSession {
    inner: tokio::sync::OnceCell<std::sync::Arc<dyn CredentialStore>>,
}

impl SecretServiceOrSession {
    /// Creates the lazy store; nothing connects until the first credential operation.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: tokio::sync::OnceCell::new(),
        }
    }

    async fn store_in_use(&self) -> &std::sync::Arc<dyn CredentialStore> {
        self.inner
            .get_or_init(|| async {
                match SecretServiceCredentialStore::connect().await {
                    Ok(store) => std::sync::Arc::new(store) as std::sync::Arc<dyn CredentialStore>,
                    Err(error) => {
                        tracing_free_warning(&error);
                        std::sync::Arc::new(crate::InMemoryCredentialStore::new())
                    }
                }
            })
            .await
    }
}

impl Default for SecretServiceOrSession {
    fn default() -> Self {
        Self::new()
    }
}

/// Writes the one-time fallback notice; `fm-credentials` has no logging dependency.
fn tracing_free_warning(error: &CredentialError) {
    eprintln!(
        "warning: no Secret Service is available ({error}); saved passwords are kept in memory for this session only"
    );
}

#[async_trait]
impl CredentialStore for SecretServiceOrSession {
    fn storage_kind(&self) -> CredentialStorageKind {
        self.inner
            .get()
            .map_or(CredentialStorageKind::Session, |store| store.storage_kind())
    }

    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError> {
        self.store_in_use().await.store(request).await
    }

    async fn resolve(
        &self,
        reference: &CredentialRef,
    ) -> Result<ResolvedCredential, CredentialError> {
        self.store_in_use().await.resolve(reference).await
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        self.store_in_use().await.delete(reference).await
    }
}
