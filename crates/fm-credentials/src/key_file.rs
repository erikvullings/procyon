//! The last resort on a computer with no credential store at all (task 0522): an encrypted file
//! whose key is a second file beside it that only the owner can read. That keeps saved passwords
//! across restarts; it protects them by file permissions alone.

use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tokio::sync::OnceCell;
use zeroize::Zeroizing;

use crate::encrypted_file::{EncryptedFileCredentialStore, KeySource};
use crate::error::CredentialError;
use crate::publish::publish_new;

const KEY_NAME: &str = "credentials.key";
const FILE_NAME: &str = "credentials-local.enc";

pub(crate) struct KeyFileStore {
    directory: PathBuf,
    store: OnceCell<EncryptedFileCredentialStore>,
}

impl KeyFileStore {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            store: OnceCell::new(),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.store.initialized()
    }

    /// The store, or `None` when it has never been needed.
    pub(crate) async fn existing(
        &self,
    ) -> Result<Option<&EncryptedFileCredentialStore>, CredentialError> {
        if !self.is_open() && !self.directory.join(KEY_NAME).exists() {
            return Ok(None);
        }
        self.open().await.map(Some)
    }

    /// The store, making its key the first time.
    pub(crate) async fn open(&self) -> Result<&EncryptedFileCredentialStore, CredentialError> {
        self.store
            .get_or_try_init(|| async {
                let key_file = self.directory.join(KEY_NAME);
                let failed = |error: std::io::Error| {
                    CredentialError::Backend(format!("{}: {error}", key_file.display()))
                };
                let file = self.directory.join(FILE_NAME);
                if !key_file.exists() {
                    // Looked at twice: another start may be making both just now.
                    if file.exists() && !key_file.exists() {
                        return Err(CredentialError::Backend(format!(
                            "{} is missing, so {} cannot be read; restore the key, or remove that file to start over",
                            key_file.display(),
                            file.display()
                        )));
                    }
                    std::fs::create_dir_all(&self.directory).map_err(failed)?;
                    let key = Zeroizing::new(STANDARD.encode(crate::random::random_bytes::<32>()));
                    match publish_new(&key_file, &key) {
                        // Another start made it first; theirs is the key.
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        written => written.map_err(failed)?,
                    }
                    // `fm-credentials` has no logging dependency.
                    eprintln!(
                        "warning: no credential store is available; saved passwords are encrypted with the key in {}, which only file permissions protect",
                        key_file.display()
                    );
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let mode = std::fs::metadata(&key_file).map_err(failed)?.permissions().mode();
                    if mode & 0o077 != 0 {
                        return Err(CredentialError::Backend(format!(
                            "{} can be read by others; run `chmod 600` on it",
                            key_file.display()
                        )));
                    }
                }
                let text = Zeroizing::new(std::fs::read_to_string(&key_file).map_err(failed)?);
                EncryptedFileCredentialStore::open(
                    file,
                    KeySource::from_key_file_text(&text)?,
                )
            })
            .await
    }
}
