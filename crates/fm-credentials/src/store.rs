//! The [`CredentialStore`] abstraction (task 0103, spec §5.3).

use async_trait::async_trait;

use crate::error::CredentialError;
use crate::ids::CredentialRef;
use crate::secret::SecretMaterial;

/// Where a credential store keeps secrets, for the connections UI (task 0522).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialStorageKind {
    /// The macOS Keychain.
    Keychain,
    /// The Windows Credential Manager.
    CredentialManager,
    /// A Linux Secret Service (GNOME Keyring, KWallet, KeePassXC).
    SecretService,
    /// An encrypted file in the application data folder.
    EncryptedFile,
    /// Process memory only; gone when the application stops.
    Session,
}

/// A request to store new secret material.
#[derive(Debug, Clone)]
pub struct StoreCredentialRequest {
    /// A human-readable label shown by the underlying OS store's own UI
    /// (for example Keychain Access), not by this application. Never secret
    /// itself.
    pub label: String,
    /// The secret content to store.
    pub secret: SecretMaterial,
}

impl StoreCredentialRequest {
    /// Builds a request from a label and secret.
    #[must_use]
    pub fn new(label: impl Into<String>, secret: SecretMaterial) -> Self {
        Self {
            label: label.into(),
            secret,
        }
    }
}

/// Secret material resolved back from a [`CredentialRef`].
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedCredential {
    /// The resolved secret content.
    pub secret: SecretMaterial,
}

/// Secure storage for secret material referenced by opaque
/// [`CredentialRef`]s, so a connection profile or any other persisted
/// document never has to hold a password, passphrase or token directly (spec
/// §5.3, §19).
///
/// macOS and Windows implementations back onto the platform's protected
/// credential store (Keychain, Credential Manager); [`crate::InMemoryCredentialStore`]
/// is a fallback for unsupported hosts and tests only - see its own
/// documentation before using it in a production host.
#[async_trait]
pub trait CredentialStore: Send + Sync {
    /// Stores new secret material, returning an opaque reference to it.
    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError>;

    /// Resolves a previously stored reference back into its secret material.
    async fn resolve(
        &self,
        reference: &CredentialRef,
    ) -> Result<ResolvedCredential, CredentialError>;

    /// Where this store keeps secrets. Defaults to [`CredentialStorageKind::Session`], so a store
    /// that forgets to say so is never presented as protected.
    fn storage_kind(&self) -> CredentialStorageKind {
        CredentialStorageKind::Session
    }

    /// Deletes stored secret material. A reference that no longer exists
    /// (including one already deleted) is reported as
    /// [`CredentialError::NotFound`], matching [`CredentialStore::resolve`]'s
    /// behaviour for the same reference.
    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError>;

    /// How many credentials are held for this session only although a persistent store could
    /// take them now (task 0522).
    async fn savable_count(&self) -> usize {
        0
    }

    /// Saves those credentials under the references they already have.
    async fn save_session(&self) -> Result<(), CredentialError> {
        Ok(())
    }
}
