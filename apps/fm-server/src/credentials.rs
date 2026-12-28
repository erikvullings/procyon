//! Selects the concrete [`CredentialStore`] this host injects into
//! [`fm_application::FileManagerService`] (task 0103).
//!
//! Mirrors `apps/fm-desktop/src-tauri/src/platform.rs`'s reasoning for
//! [`fm_platform::PlatformAdapter`] selection: `fm-application` is
//! target-agnostic and must not depend on every OS-specific credential-store
//! crate just to pick one at runtime, so the `#[cfg(target_os = ...)]`
//! branch lives here in the host binary instead.
//!
//! Like the platform adapter, credential storage is local to wherever this
//! server process itself runs, so this host selects a real
//! Keychain/Credential Manager-backed store on macOS/Windows, matching task
//! 0103's acceptance criteria. Any other host OS falls back to
//! [`fm_credentials::InMemoryCredentialStore`], which is explicitly not
//! protected storage (see that type's documentation).

use std::path::Path;
use std::sync::Arc;

use fm_credentials::{
    CredentialStore, EncryptedFileCredentialStore, InMemoryCredentialStore, KeySource,
};

pub use fm_credentials::{KEY_FILE_VARIABLE, PASSPHRASE_VARIABLE};

/// Where headless hosts keep credentials when the OS has no store of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CredentialStorage {
    /// The OS store on macOS and Windows; on Linux an encrypted file keyed from the Secret Service (or
    /// from a configured key); elsewhere an encrypted file when a key is configured.
    #[default]
    Auto,
    /// Process memory only; credentials are gone at restart.
    Memory,
}

/// Builds the credential store for the current server build target.
///
/// A configured key (`FM_CREDENTIALS_KEY_FILE` or `FM_CREDENTIALS_PASSPHRASE`) selects an
/// encrypted file in `data_directory` on any OS. Without one, macOS and Windows keep their native
/// store, Linux keeps the key in the Secret Service when there is one, and other hosts keep
/// credentials in memory only with a warning (task 0522).
pub(crate) fn build_credential_store(
    storage: CredentialStorage,
    data_directory: &Path,
) -> Result<Arc<dyn CredentialStore>, String> {
    if storage == CredentialStorage::Memory {
        tracing::warn!("credentials are kept in memory only and are lost at restart");
        return Ok(Arc::new(InMemoryCredentialStore::new()));
    }
    // An explicitly configured key always selects the encrypted file, on any OS. A key that is
    // set but wrong or unreadable is an operator mistake, so startup stops instead of silently
    // keeping nothing.
    match KeySource::from_environment() {
        Ok(Some(key)) => {
            match EncryptedFileCredentialStore::open(data_directory.join("credentials.enc"), key) {
                Ok(store) => Ok(Arc::new(store)),
                Err(error) => Err(format!(
                    "the encrypted credential file could not be opened: {error}"
                )),
            }
        }
        // A portable install leaves nothing behind on the computer, the OS store included.
        Ok(None) if fm_application::data_dirs::portable_root().is_some() => {
            tracing::warn!(
                "portable mode without {PASSPHRASE_VARIABLE} or {KEY_FILE_VARIABLE}: credentials are kept in memory only"
            );
            Ok(Arc::new(InMemoryCredentialStore::new()))
        }
        Ok(None) => Ok(native_or_memory_store(data_directory)),
        Err(error) => Err(format!("the credential key could not be read: {error}")),
    }
}

#[cfg(target_os = "macos")]
fn native_or_memory_store(_data_directory: &Path) -> Arc<dyn CredentialStore> {
    Arc::new(fm_credentials_macos::MacosCredentialStore::new())
}

#[cfg(target_os = "windows")]
fn native_or_memory_store(_data_directory: &Path) -> Arc<dyn CredentialStore> {
    Arc::new(fm_credentials_windows::WindowsCredentialStore::new())
}

/// Linux: an encrypted file whose key lives in the Secret Service when a keyring session is
/// reachable (checked at the first credential operation), otherwise memory with a warning.
#[cfg(target_os = "linux")]
fn native_or_memory_store(data_directory: &Path) -> Arc<dyn CredentialStore> {
    Arc::new(fm_credentials::SecretServiceKeyedFile::new(
        data_directory.join("credentials.enc"),
        data_directory.join("credentials.key-ref"),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn native_or_memory_store(_data_directory: &Path) -> Arc<dyn CredentialStore> {
    tracing::warn!(
        "no {KEY_FILE_VARIABLE} or {PASSPHRASE_VARIABLE} is set; credentials are kept in memory only and are lost at restart"
    );
    Arc::new(InMemoryCredentialStore::new())
}
