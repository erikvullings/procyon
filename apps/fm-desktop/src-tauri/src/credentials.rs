//! Selects the concrete [`CredentialStore`] this host injects into
//! [`fm_application::FileManagerService`] (task 0103).
//!
//! Mirrors `platform.rs`'s [`fm_platform::PlatformAdapter`] selection
//! exactly: `fm-application` is target-agnostic and must not depend on every
//! OS-specific credential-store crate just to pick one at runtime.

use std::sync::Arc;

use fm_credentials::CredentialStore;

/// Builds the credential store for the current desktop build target.
///
/// macOS builds get the real [`fm_credentials_macos::MacosCredentialStore`]
/// (Keychain); Windows builds get [`fm_credentials_windows::WindowsCredentialStore`]
/// (Credential Manager); any other target falls back to
/// [`fm_credentials::InMemoryCredentialStore`], which is explicitly not
/// protected storage (see that type's documentation).
#[must_use]
pub(crate) fn build_credential_store(data_directory: &std::path::Path) -> Arc<dyn CredentialStore> {
    if let Some(root) = fm_application::data_dirs::portable_root() {
        return portable_credential_store(root);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = data_directory;
    #[cfg(target_os = "macos")]
    {
        Arc::new(fm_credentials_macos::MacosCredentialStore::new())
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(fm_credentials_windows::WindowsCredentialStore::new())
    }
    #[cfg(target_os = "linux")]
    {
        // Secret Service (GNOME Keyring, KWallet, KeePassXC), or a private key file where
        // there is none (task 0522).
        Arc::new(fm_credentials::secret_service_or_key_file(
            data_directory.to_owned(),
        ))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Arc::new(fm_credentials::InMemoryCredentialStore::new())
    }
}

/// Portable mode never touches the OS store: an encrypted file in the portable folder when a key
/// is configured (task 0522), otherwise memory only.
fn portable_credential_store(root: &std::path::Path) -> Arc<dyn CredentialStore> {
    let file = root.join("credentials.enc");
    let store = fm_credentials::KeySource::from_environment().and_then(|key| {
        let Some(key) = key else {
            return Ok(None);
        };
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        fm_credentials::EncryptedFileCredentialStore::open(file, key)
            .map(Some)
            .map_err(|error| error.to_string())
    });
    match store {
        Ok(Some(store)) => Arc::new(store),
        Ok(None) => {
            tracing::warn!("portable mode without a credential key: credentials last until exit");
            Arc::new(fm_credentials::InMemoryCredentialStore::new())
        }
        Err(error) => {
            tracing::error!(%error, "credential file not usable; credentials last until exit");
            Arc::new(fm_credentials::InMemoryCredentialStore::new())
        }
    }
}
