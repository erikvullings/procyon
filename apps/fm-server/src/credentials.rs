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

/// Takes the passphrase out of this process's environment, where any program of the same user
/// (a shell of the terminal, an agent command, a git hook) could read it, even from one that did
/// not inherit it (`/proc/<pid>/environ`, `ps e`). The server starts itself again without the
/// variable and passes the passphrase on standard input. Call once, before anything else starts.
///
/// Windows has no such re-exec; there the variable is only withheld from the programs started.
///
/// # Errors
/// The passphrase cannot be handed on; starting with it exposed would be worse than not starting.
pub fn hide_passphrase(from_stdin: bool) -> std::io::Result<()> {
    if from_stdin {
        let mut passphrase = zeroize::Zeroizing::new(String::new());
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut passphrase)?;
        fm_credentials::hand_over_passphrase(passphrase);
        return Ok(());
    }
    #[cfg(unix)]
    if let Some(passphrase) = std::env::var_os(PASSPHRASE_VARIABLE) {
        use std::io::Write as _;
        use std::os::unix::ffi::OsStringExt as _;
        use std::os::unix::process::CommandExt as _;

        let passphrase = zeroize::Zeroizing::new(passphrase.into_vec());
        // Written before anyone reads, so it must fit the pipe's buffer.
        if passphrase.len() > 4096 {
            return Err(std::io::Error::other(
                "the passphrase is longer than 4096 bytes",
            ));
        }
        let (reader, mut writer) = std::io::pipe()?;
        writer.write_all(&passphrase)?;
        drop(writer);
        let mut arguments = std::env::args_os();
        let name = arguments.next().unwrap_or_default();
        return Err(std::process::Command::new(std::env::current_exe()?)
            .arg0(name)
            .arg(PASSPHRASE_FROM_STDIN_FLAG)
            .args(arguments)
            .env_remove(PASSPHRASE_VARIABLE)
            .stdin(reader)
            .exec());
    }
    Ok(())
}

/// The argument [`hide_passphrase`] restarts the server with.
#[cfg(unix)]
const PASSPHRASE_FROM_STDIN_FLAG: &str = "--passphrase-from-stdin";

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
                // Passwords saved before the key was configured stay readable.
                Ok(store) => Ok(Arc::new(fm_credentials::FallbackStore::over(
                    Arc::new(store),
                    data_directory.to_owned(),
                ))),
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
    Arc::new(fm_credentials::secret_service_keyed_file(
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
