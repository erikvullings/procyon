//! The [`FileSystemProvider`] over an unlocked vault: cleartext names and content outside,
//! ciphertext nodes on the underlying provider.

mod filesystem;
mod stream;
mod tree;

use std::collections::HashMap;
use std::io::{self, Cursor};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    CopyCommitOptions, DirectoryPage, EntryRef, FileSystemProvider, ListOptions,
    ProviderCapabilities, ProviderReadStream, ProviderWriteStream, RemoveOptions,
    TransferCapabilities, TransferEndpoint, VfsError, WriteOptions,
};
use sha2::{Digest, Sha256};
use stream::{Encrypting, decrypting};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::content::{self, CHUNK_LEN, FileKey, HEADER_LEN, SEALED_CHUNK_LEN};
use crate::keys::{
    self, MasterKeys, MasterkeyFile, ScryptCost, sign_vault_config, verify_vault_config,
};
use crate::{VaultError, names};

/// The URI scheme and provider id of an unlocked vault.
pub const SCHEME: &str = "vault";

const CONFIG: &str = "vault.cryptomator";
const MASTERKEY: &str = "masterkey.cryptomator";
const BACKUP: &str = "masterkey.cryptomator.bkup";
const DIRECTORY_ID: &str = "dir.c9r";
const SYMLINK: &str = "symlink.c9r";
const CONTENTS: &str = "contents.c9r";
const LONG_NAME: &str = "name.c9s";
const LONG_SUFFIX: &str = ".c9s";
/// No file of a vault's own bookkeeping is larger.
const MAX_SMALL_FILE: u64 = 64 * 1024;

/// Finds the provider holding a vault's folder.
pub type Underlying =
    Arc<dyn Fn(&Location) -> Result<Arc<dyn FileSystemProvider>, VfsError> + Send + Sync>;

/// An unlocked vault. Its keys are wiped when the last user drops it.
struct Vault {
    root: Location,
    files: Arc<dyn FileSystemProvider>,
    keys: MasterKeys,
    threshold: usize,
    used: Mutex<Instant>,
    /// Set on locking, so streams already open stop too.
    locked: AtomicBool,
}

/// Where a name lives: its directory's ciphertext folder and its encrypted form.
struct Place {
    node: Location,
    /// The full encrypted name, when it is stored shortened.
    long: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    File,
    Directory,
    Symlink,
}

struct Node {
    kind: NodeKind,
    /// The underlying entry carrying the content, or the folder of a directory.
    stored: EntrySummary,
}

/// Cryptomator vaults on any provider, as locations `vault://<id>/…`.
pub struct VaultProvider {
    underlying: Underlying,
    open: Mutex<HashMap<String, Arc<Vault>>>,
    cost: ScryptCost,
}

impl From<VaultError> for VfsError {
    fn from(error: VaultError) -> Self {
        match error {
            VaultError::WrongPassphrase | VaultError::WrongRecoveryKey => {
                Self::AuthenticationFailed {
                    message: error.to_string(),
                }
            }
            _ => Self::Io {
                message: error.to_string(),
            },
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The stable id of the vault in the folder `root`: bookmarks survive a lock and a restart.
fn vault_id(root: &Location) -> String {
    let digest = Sha256::digest(root.uri.trim_end_matches('/').as_bytes());
    data_encoding::HEXLOWER.encode(&digest[..16])
}

fn vault_location(id: &str) -> Location {
    Location::new(ProviderId::new(SCHEME), format!("{SCHEME}://{id}/"))
}

fn id_of(location: &Location) -> Result<&str, VfsError> {
    location
        .uri
        .strip_prefix("vault://")
        .and_then(|rest| rest.split('/').next())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| invalid(location))
}

fn invalid(location: &Location) -> VfsError {
    VfsError::InvalidLocation {
        location: location.uri.clone(),
    }
}

fn not_found(location: &Location) -> VfsError {
    VfsError::NotFound {
        location: location.uri.clone(),
    }
}

fn exists_error(location: &Location) -> VfsError {
    VfsError::AlreadyExists {
        location: location.uri.clone(),
    }
}

fn child(parent: &Location, name: &str) -> Result<Location, VfsError> {
    parent.join(name).map_err(|_| invalid(parent))
}

/// The names leading from the vault's root to `location`.
fn segments(location: &Location) -> Result<Vec<String>, VfsError> {
    let mut names = Vec::new();
    let mut at = location.clone();
    while let Some(parent) = at.parent().map_err(|_| invalid(location))? {
        names.push(at.name().map_err(|_| invalid(location))?);
        at = parent;
    }
    names.reverse();
    Ok(names)
}

fn reference(location: Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location,
    }
}

/// The underlying entry at `location`, when there is one.
async fn probe(
    files: &dyn FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<Option<EntrySummary>, VfsError> {
    match files
        .inspect(&reference(location.clone()), cancellation.clone())
        .await
    {
        Ok(summary) => Ok(Some(summary)),
        Err(VfsError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

async fn list_all(
    files: &dyn FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<Vec<EntrySummary>, VfsError> {
    let mut entries = Vec::new();
    let mut options = ListOptions {
        page_size: 1000,
        continuation_token: None,
    };
    loop {
        let page = files
            .list(location, options.clone(), cancellation.clone())
            .await?;
        entries.extend(page.entries);
        if !page.has_more {
            return Ok(entries);
        }
        options.continuation_token = page.continuation_token;
    }
}

async fn read_small(
    files: &dyn FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, VfsError> {
    let stream = files
        .open_read(&reference(location.clone()), cancellation.clone())
        .await?;
    let mut content = Vec::new();
    stream
        .take(MAX_SMALL_FILE + 1)
        .read_to_end(&mut content)
        .await
        .map_err(io_error)?;
    if content.len() as u64 > MAX_SMALL_FILE {
        return Err(VaultError::Damaged("an oversized vault file").into());
    }
    Ok(content)
}

async fn write_new(
    files: &dyn FileSystemProvider,
    location: &Location,
    content: &[u8],
    overwrite: bool,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let options = WriteOptions {
        overwrite,
        modified_unix_seconds: None,
    };
    let mut writer = files
        .open_write(location, options, cancellation.clone())
        .await?;
    writer.write_all(content).await.map_err(io_error)?;
    writer.shutdown().await.map_err(io_error)
}

fn io_error(error: io::Error) -> VfsError {
    VfsError::Io {
        message: error.to_string(),
    }
}

impl VaultProvider {
    /// `underlying` resolves the provider of a vault's folder.
    #[must_use]
    pub fn new(underlying: Underlying) -> Self {
        Self {
            underlying,
            open: Mutex::default(),
            cost: ScryptCost::DEFAULT,
        }
    }

    /// The cost of masterkey files written from now on (tests use a cheap one).
    #[must_use]
    pub fn with_scrypt_cost(mut self, cost: ScryptCost) -> Self {
        self.cost = cost;
        self
    }

    fn files(&self, root: &Location) -> Result<Arc<dyn FileSystemProvider>, VfsError> {
        if root.provider_id.as_str() == SCHEME {
            return Err(VaultError::Unsupported("a vault inside a vault").into());
        }
        (self.underlying)(root)
    }

    async fn masterkey_file(
        &self,
        root: &Location,
        cancellation: &CancellationToken,
    ) -> Result<MasterkeyFile, VfsError> {
        let files = self.files(root)?;
        let bytes = read_small(&*files, &child(root, MASTERKEY)?, cancellation).await?;
        Ok(MasterkeyFile::parse(&bytes)?)
    }

    async fn keys_from_passphrase(
        &self,
        root: &Location,
        passphrase: &str,
    ) -> Result<MasterKeys, VfsError> {
        let file = self.masterkey_file(root, &CancellationToken::new()).await?;
        let passphrase = Zeroizing::new(passphrase.to_owned());
        // scrypt is slow on purpose.
        Ok(
            tokio::task::spawn_blocking(move || file.unlock(&passphrase))
                .await
                .map_err(|_| VfsError::Cancelled)??,
        )
    }

    async fn seal(&self, keys: &MasterKeys, passphrase: &str) -> Result<Vec<u8>, VfsError> {
        let keys = MasterKeys::from_raw(keys.raw());
        let passphrase = Zeroizing::new(passphrase.to_owned());
        let cost = self.cost;
        Ok(tokio::task::spawn_blocking(move || {
            MasterkeyFile::seal_with(&keys, &passphrase, &keys::random::<8>()?, cost, 999)
        })
        .await
        .map_err(|_| VfsError::Cancelled)??
        .to_json())
    }

    /// The nearest folder, `folder` itself or one above it, that holds a vault.
    pub async fn vault_folder(&self, folder: &Location) -> Result<Option<Location>, VfsError> {
        let files = self.files(folder)?;
        let cancellation = CancellationToken::new();
        let mut at = folder.clone();
        loop {
            match probe(&*files, &child(&at, CONFIG)?, &cancellation).await {
                Ok(Some(_)) => return Ok(Some(at)),
                Ok(None) => {}
                // A folder above that may not be looked into holds nothing we could open.
                Err(error) if at == *folder => return Err(error),
                Err(_) => return Ok(None),
            }
            match at.parent().map_err(|_| invalid(folder))? {
                Some(parent) => at = parent,
                None => return Ok(None),
            }
        }
    }

    /// Whether `folder` holds nothing but hidden files.
    pub async fn is_empty(&self, folder: &Location) -> Result<bool, VfsError> {
        let files = self.files(folder)?;
        let entries = list_all(&*files, folder, &CancellationToken::new()).await?;
        Ok(entries.iter().all(|entry| entry.name.starts_with('.')))
    }

    /// Makes the plain folder `name` in `parent`, for a new vault.
    pub async fn new_folder(&self, parent: &Location, name: &str) -> Result<Location, VfsError> {
        let files = self.files(parent)?;
        let created = files
            .create_directory(parent, name, CancellationToken::new())
            .await?;
        Ok(created.location)
    }

    /// Makes a vault in the folder `root` and returns its recovery key, which is not kept.
    pub async fn create(
        &self,
        root: &Location,
        passphrase: &str,
    ) -> Result<Zeroizing<String>, VfsError> {
        let files = self.files(root)?;
        let cancellation = CancellationToken::new();
        for name in [CONFIG, MASTERKEY] {
            if probe(&*files, &child(root, name)?, &cancellation)
                .await?
                .is_some()
            {
                return Err(exists_error(root));
            }
        }
        let keys = MasterKeys::generate()?;
        let masterkey = self.seal(&keys, passphrase).await?;
        let config = sign_vault_config(&keys, &uuid::Uuid::new_v4().to_string());
        let vault = Vault {
            root: root.clone(),
            files: files.clone(),
            keys,
            threshold: 220,
            used: Mutex::new(Instant::now()),
            locked: AtomicBool::new(false),
        };
        vault.create_content_folder("", &cancellation).await?;
        write_new(
            &*files,
            &child(root, MASTERKEY)?,
            &masterkey,
            false,
            &cancellation,
        )
        .await?;
        write_new(
            &*files,
            &child(root, CONFIG)?,
            config.as_bytes(),
            false,
            &cancellation,
        )
        .await?;
        Ok(vault.keys.recovery_key())
    }

    /// Opens the vault in `root` and returns its location.
    pub async fn unlock(&self, root: &Location, passphrase: &str) -> Result<Location, VfsError> {
        let keys = self.keys_from_passphrase(root, passphrase).await?;
        self.unlock_with_keys(root, keys).await
    }

    /// [`Self::unlock`] with keys kept from an earlier unlock; the signature still has to match.
    pub async fn unlock_with_keys(
        &self,
        root: &Location,
        keys: MasterKeys,
    ) -> Result<Location, VfsError> {
        let files = self.files(root)?;
        let cancellation = CancellationToken::new();
        let token = read_small(&*files, &child(root, CONFIG)?, &cancellation).await?;
        let token =
            String::from_utf8(token).map_err(|_| VaultError::Damaged("vault.cryptomator"))?;
        let config = verify_vault_config(&keys, &token)?;
        let id = vault_id(root);
        let vault = Vault {
            root: root.clone(),
            files,
            keys,
            threshold: config.shortening_threshold,
            used: Mutex::new(Instant::now()),
            locked: AtomicBool::new(false),
        };
        lock(&self.open).insert(id.clone(), Arc::new(vault));
        Ok(vault_location(&id))
    }

    /// The keys of an unlocked vault, for a credential store to keep.
    #[must_use]
    pub fn keys(&self, location: &Location) -> Option<Zeroizing<[u8; 64]>> {
        let id = id_of(location).ok()?;
        lock(&self.open)
            .get(id)
            .map(|vault| Zeroizing::new(*vault.keys.raw()))
    }

    /// The unlocked vaults as (vault location, underlying folder).
    #[must_use]
    pub fn unlocked(&self) -> Vec<(Location, Location)> {
        lock(&self.open)
            .iter()
            .map(|(id, vault)| (vault_location(id), vault.root.clone()))
            .collect()
    }

    /// The folder of the unlocked vault holding `location`.
    #[must_use]
    pub fn folder_of(&self, location: &Location) -> Option<Location> {
        let id = id_of(location).ok()?;
        lock(&self.open).get(id).map(|vault| vault.root.clone())
    }

    /// Forgets the keys of the vault holding `location`. Whether it was unlocked.
    pub fn lock(&self, location: &Location) -> bool {
        let removed = id_of(location)
            .ok()
            .and_then(|id| lock(&self.open).remove(id));
        removed
            .inspect(|vault| vault.locked.store(true, Ordering::Release))
            .is_some()
    }

    /// Locks every vault and returns each as (vault location, underlying folder).
    pub fn lock_all(&self) -> Vec<(Location, Location)> {
        lock(&self.open)
            .drain()
            .map(|(id, vault)| {
                vault.locked.store(true, Ordering::Release);
                (vault_location(&id), vault.root.clone())
            })
            .collect()
    }

    /// Locks the vaults nothing has used for `idle`, returned like [`Self::lock_all`].
    pub fn lock_idle(&self, idle: Duration) -> Vec<(Location, Location)> {
        let mut locked = Vec::new();
        lock(&self.open).retain(|id, vault| {
            // A stream or operation still holds the vault.
            let busy = Arc::strong_count(vault) > 1;
            let keep = busy || lock(&vault.used).elapsed() < idle;
            if !keep {
                locked.push((vault_location(id), vault.root.clone()));
            }
            keep
        });
        locked
    }

    async fn replace_masterkey(
        &self,
        root: &Location,
        keys: &MasterKeys,
        passphrase: &str,
    ) -> Result<(), VfsError> {
        let files = self.files(root)?;
        let cancellation = CancellationToken::new();
        let current = child(root, MASTERKEY)?;
        let previous = read_small(&*files, &current, &cancellation).await?;
        write_new(
            &*files,
            &child(root, BACKUP)?,
            &previous,
            true,
            &cancellation,
        )
        .await?;
        let sealed = self.seal(keys, passphrase).await?;
        // Published whole: a half-written masterkey file would lose the vault.
        let temporary = child(root, "masterkey.cryptomator.tmp")?;
        write_new(&*files, &temporary, &sealed, true, &cancellation).await?;
        files
            .commit_copy(
                &reference(temporary.clone()),
                &temporary,
                &current,
                CopyCommitOptions {
                    overwrite: true,
                    preserve_metadata: false,
                },
                cancellation,
            )
            .await?;
        Ok(())
    }

    /// Re-wraps the masterkeys under a new passphrase.
    pub async fn change_passphrase(
        &self,
        root: &Location,
        old: &str,
        new: &str,
    ) -> Result<(), VfsError> {
        let keys = self.keys_from_passphrase(root, old).await?;
        self.replace_masterkey(root, &keys, new).await
    }

    /// Sets a new passphrase with the recovery key, for a forgotten one.
    pub async fn reset_passphrase(
        &self,
        root: &Location,
        recovery_key: &str,
        new: &str,
    ) -> Result<(), VfsError> {
        let keys = MasterKeys::from_recovery_key(recovery_key)?;
        let files = self.files(root)?;
        let token = read_small(&*files, &child(root, CONFIG)?, &CancellationToken::new()).await?;
        verify_vault_config(&keys, &String::from_utf8_lossy(&token))
            .map_err(|_| VaultError::WrongRecoveryKey)?;
        self.replace_masterkey(root, &keys, new).await
    }

    fn vault(&self, location: &Location) -> Result<Arc<Vault>, VfsError> {
        self.validate_location(location)?;
        let vault = lock(&self.open)
            .get(id_of(location)?)
            .cloned()
            .ok_or_else(|| VfsError::AuthenticationFailed {
                message: "the vault is locked".to_owned(),
            })?;
        *lock(&vault.used) = Instant::now();
        Ok(vault)
    }
}
