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
use zeroize::Zeroizing;

/// Environment variable naming a file with the base64 of 32 random bytes, the key of the
/// encrypted credential file (task 0522).
pub const KEY_FILE_VARIABLE: &str = "FM_CREDENTIALS_KEY_FILE";
/// Environment variable holding a passphrase the encrypted credential file's key is derived from.
pub const PASSPHRASE_VARIABLE: &str = "FM_CREDENTIALS_PASSPHRASE";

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

/// Reads the encryption key from the environment, key file first.
fn key_from_environment() -> Result<Option<KeySource>, String> {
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
        let text = Zeroizing::new(
            std::fs::read_to_string(&path)
                .map_err(|error| format!("{KEY_FILE_VARIABLE} ({path}) is unreadable: {error}"))?,
        );
        return KeySource::from_key_file_text(&text)
            .map(Some)
            .map_err(|error| format!("{KEY_FILE_VARIABLE} ({path}): {error}"));
    }
    Ok(std::env::var(PASSPHRASE_VARIABLE)
        .ok()
        .filter(|passphrase| !passphrase.is_empty())
        .map(|passphrase| KeySource::Passphrase(Zeroizing::new(passphrase))))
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
    match key_from_environment() {
        Ok(Some(key)) => {
            match EncryptedFileCredentialStore::open(data_directory.join("credentials.enc"), key) {
                Ok(store) => Ok(Arc::new(store)),
                Err(error) => Err(format!(
                    "the encrypted credential file could not be opened: {error}"
                )),
            }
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
