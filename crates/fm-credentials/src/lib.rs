//! Secure credential storage for application-managed connections (task 0103,
//! spec §5.3, §19).
//!
//! [`CredentialStore`] is the seam every host injects a platform-appropriate
//! implementation behind: `fm-credentials-macos` (Keychain) and
//! `fm-credentials-windows` (Credential Manager) are separate crates, each
//! gated with a whole-crate `#![cfg(target_os = "...")]` so the workspace
//! still builds everywhere (see `docs/decisions/0010-native-platform-adapters.md`).
//! [`InMemoryCredentialStore`] here is the explicit, documented fallback for
//! any other host and for tests - never a silent substitute for real
//! protected storage on macOS/Windows.
//!
//! Secret material is always represented by the tagged [`SecretMaterial`]
//! enum, never a generic string/byte map, and is never `Debug`-printable in
//! a form that reveals its content (spec §19 "no secret logging").

pub mod codec;
mod encrypted_file;
mod error;
mod fallback;
mod ids;
mod key_file;
mod keyring_key;
mod memory;
mod publish;
mod random;
mod secret;
#[cfg(target_os = "linux")]
mod secret_service;
mod session;
mod store;

pub use encrypted_file::hand_over_passphrase;
pub use encrypted_file::{
    EncryptedFileCredentialStore, KEY_FILE_VARIABLE, KeySource, PASSPHRASE_VARIABLE,
    SECRET_ENVIRONMENT_VARIABLES,
};
pub use error::CredentialError;
pub use fallback::{Connect, ConnectError, Connecting, FallbackStore, KeepsReferences};
pub use ids::{CredentialRef, CredentialRefParseError};
pub use keyring_key::key_from_keyring;
pub use memory::InMemoryCredentialStore;
pub use random::random_bytes;
pub use secret::SecretMaterial;
#[cfg(target_os = "linux")]
pub use secret_service::{
    SecretServiceCredentialStore, secret_service_keyed_file, secret_service_or_key_file,
};
pub use session::SessionCredentialStore;
pub use store::{
    CredentialStorageKind, CredentialStore, ResolvedCredential, StoreCredentialRequest,
};
