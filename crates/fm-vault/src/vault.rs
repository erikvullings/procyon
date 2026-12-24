//! The vault file: a TOML document in an `age` passphrase envelope, so `age -d` opens it without
//! Procyon.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use age::secrecy::{ExposeSecret as _, SecretString};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{ImportStatus, Item, ItemDraft, VaultError, import};

const FORMAT_VERSION: u32 = 1;
/// Refuse to read anything larger: a vault is text a person typed.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Highest scrypt cost accepted from a file, so a crafted one cannot exhaust memory.
const MAX_WORK_FACTOR: u8 = 20;

/// The scrypt cost (log2) used when writing.
#[derive(Debug, Clone, Copy)]
pub struct WorkFactor(u8);

impl WorkFactor {
    /// What the `age` command line tool uses.
    pub const STANDARD: Self = Self(18);
    /// Only for tests.
    pub const INSECURE_FOR_TESTS: Self = Self(4);
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    items: Vec<Item>,
    #[serde(flatten)]
    extra: toml::Table,
}

/// An unlocked vault.
pub struct Vault {
    path: PathBuf,
    password: SecretString,
    work_factor: WorkFactor,
    document: Document,
    /// Hash of the file as last read or written, to notice changes from elsewhere.
    revision: blake3::Hash,
}

impl Vault {
    /// Makes a new, empty vault. Never replaces a file.
    pub fn create(
        path: impl Into<PathBuf>,
        password: &str,
        work_factor: WorkFactor,
    ) -> Result<Self, VaultError> {
        let path = path.into();
        if password.is_empty() {
            return Err(VaultError::EmptyPassword);
        }
        let password = SecretString::from(password.to_owned());
        let document = Document {
            version: FORMAT_VERSION,
            items: Vec::new(),
            extra: toml::Table::new(),
        };
        let bytes = encrypt(&serialize(&document)?, &password, work_factor)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = private_options().open(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                VaultError::AlreadyExists
            } else {
                error.into()
            }
        })?;
        if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
            // A half-written file would block the next attempt and read as damaged.
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(Self {
            path: std::fs::canonicalize(&path)?,
            password,
            work_factor,
            document,
            revision: blake3::hash(&bytes),
        })
    }

    /// Opens an existing vault without changing it.
    pub fn open(
        path: impl Into<PathBuf>,
        password: &str,
        work_factor: WorkFactor,
    ) -> Result<Self, VaultError> {
        // Saving renames over the file: through a link that would replace the link and leave its
        // target behind.
        let path = path.into();
        let path = std::fs::canonicalize(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                VaultError::Missing
            } else {
                error.into()
            }
        })?;
        let password = SecretString::from(password.to_owned());
        let (document, revision) = read(&path, &password)?;
        Ok(Self {
            path,
            password,
            work_factor,
            document,
            revision,
        })
    }

    /// Where the previous version is kept.
    #[must_use]
    pub fn backup_path(path: &Path) -> PathBuf {
        sibling(path, ".bak")
    }

    /// The vault file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The master password this vault was opened with, for a host that keeps it in the
    /// operating system's key store.
    #[must_use]
    pub fn password(&self) -> &str {
        self.password.expose_secret()
    }

    /// Re-encrypts the file and its backup under another password. A copy the old password
    /// still opens is not left beside the vault.
    pub fn change_password(&mut self, current: &str, new: &str) -> Result<(), VaultError> {
        if current != self.password.expose_secret() {
            return Err(VaultError::WrongPassword);
        }
        if new.is_empty() {
            return Err(VaultError::EmptyPassword);
        }
        let password = SecretString::from(new.to_owned());
        let bytes = encrypt(&serialize(&self.document)?, &password, self.work_factor)?;
        let _lock = self.lock_file()?;
        self.check_unchanged()?;
        // Removed first: a failure in between must not leave a copy for the old password.
        let backup = Self::backup_path(&self.path);
        match std::fs::remove_file(&backup) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        write_atomically(&self.path, &bytes)?;
        self.password = password;
        self.revision = blake3::hash(&bytes);
        // The new file is in place; a missing backup only until the next save.
        let _ = write_atomically(&backup, &bytes);
        Ok(())
    }

    /// Whether each of `items` would be added by [`Vault::import`].
    #[must_use]
    pub fn import_status(&self, items: &[Item]) -> Vec<ImportStatus> {
        import::status(&self.document.items, items)
    }

    /// Adds the items that are not in the vault yet, in one save. Existing items stay as they
    /// are. Returns how many were added.
    pub fn import(&mut self, items: Vec<Item>) -> Result<usize, VaultError> {
        let status = self.import_status(&items);
        let before = self.document.items.len();
        self.document.items.extend(
            items
                .into_iter()
                .zip(status)
                .filter(|(_, status)| *status != ImportStatus::Duplicate)
                .map(|(item, _)| item),
        );
        let added = self.document.items.len() - before;
        if added > 0
            && let Err(error) = self.save()
        {
            self.document.items.truncate(before);
            return Err(error);
        }
        Ok(added)
    }

    /// Reads the file again, taking over changes made elsewhere.
    pub fn reload(&mut self) -> Result<(), VaultError> {
        (self.document, self.revision) = read(&self.path, &self.password)?;
        Ok(())
    }

    /// One item.
    #[must_use]
    pub fn item(&self, id: Uuid) -> Option<&Item> {
        self.document.items.iter().find(|item| item.id == id)
    }

    /// The items matching `query` (all for an empty one), by title. Secrets are not searched.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&Item> {
        let query = query.trim().to_lowercase();
        let mut found: Vec<&Item> = self
            .document
            .items
            .iter()
            .filter(|item| query.is_empty() || item.matches(&query))
            .collect();
        found.sort_by_cached_key(|item| (item.title.to_lowercase(), item.id));
        found
    }

    /// Adds or changes an item and writes the file.
    pub fn save_item(&mut self, draft: ItemDraft) -> Result<Uuid, VaultError> {
        let now = Utc::now();
        match draft.id {
            Some(id) => {
                let index = self.index(id)?;
                let item = draft.apply(Some(&self.document.items[index]), now)?;
                let previous = std::mem::replace(&mut self.document.items[index], item);
                if let Err(error) = self.save() {
                    self.document.items[index] = previous;
                    return Err(error);
                }
                Ok(id)
            }
            None => {
                let item = draft.apply(None, now)?;
                let id = item.id;
                self.document.items.push(item);
                if let Err(error) = self.save() {
                    self.document.items.pop();
                    return Err(error);
                }
                Ok(id)
            }
        }
    }

    /// Removes an item and writes the file.
    pub fn delete_item(&mut self, id: Uuid) -> Result<(), VaultError> {
        let index = self.index(id)?;
        let removed = self.document.items.remove(index);
        if let Err(error) = self.save() {
            self.document.items.insert(index, removed);
            return Err(error);
        }
        Ok(())
    }

    /// Marks a recovery code as spent, or not.
    pub fn set_recovery_code_used(
        &mut self,
        id: Uuid,
        code: usize,
        used: bool,
    ) -> Result<(), VaultError> {
        let index = self.index(id)?;
        let previous = self.document.items[index].clone();
        let item = &mut self.document.items[index];
        item.recovery_codes
            .get_mut(code)
            .ok_or(VaultError::NotFound)?
            .used = used;
        item.modified = Utc::now();
        if let Err(error) = self.save() {
            self.document.items[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    fn index(&self, id: Uuid) -> Result<usize, VaultError> {
        self.document
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or(VaultError::NotFound)
    }

    /// Writes the document atomically, keeping the previous file as the backup.
    fn save(&mut self) -> Result<(), VaultError> {
        let bytes = encrypt(
            &serialize(&self.document)?,
            &self.password,
            self.work_factor,
        )?;
        let _lock = self.lock_file()?;
        let current = self.check_unchanged()?;
        write_atomically(&Self::backup_path(&self.path), &current)?;
        write_atomically(&self.path, &bytes)?;
        self.revision = blake3::hash(&bytes);
        Ok(())
    }

    /// Held while writing, against another process saving the same vault.
    fn lock_file(&self) -> Result<std::fs::File, VaultError> {
        let lock_path = sibling(&self.path, ".lock");
        // A link or pipe planted there would create a file elsewhere, or block.
        if std::fs::symlink_metadata(&lock_path).is_ok_and(|found| !found.is_file()) {
            return Err(std::io::Error::other("the vault lock is not a plain file").into());
        }
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)?;
        lock.lock()?;
        Ok(lock)
    }

    /// The file's bytes, if nobody else changed it since it was read.
    fn check_unchanged(&self) -> Result<Vec<u8>, VaultError> {
        let current = read_bytes(&self.path)?;
        if blake3::hash(&current) != self.revision {
            return Err(VaultError::ChangedOnDisk);
        }
        Ok(current)
    }

    /// Writes hand-made TOML as a vault.
    #[doc(hidden)]
    pub fn write_plain_for_tests(
        path: &Path,
        password: &str,
        work_factor: WorkFactor,
        toml_text: &str,
    ) -> Result<(), VaultError> {
        let password = SecretString::from(password.to_owned());
        std::fs::write(path, encrypt(toml_text, &password, work_factor)?)?;
        Ok(())
    }

    /// The decrypted document.
    #[doc(hidden)]
    pub fn plain_for_tests(&self) -> Result<String, VaultError> {
        serialize(&self.document).map(|text| text.to_string())
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn private_options() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let temporary = sibling(path, ".tmp");
    // A stale file could carry looser permissions; start from nothing.
    let _ = std::fs::remove_file(&temporary);
    let written = (|| {
        let mut file = private_options().open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    Ok(written?)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, VaultError> {
    let file = std::fs::File::open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            VaultError::Missing
        } else {
            error.into()
        }
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(VaultError::Damaged);
    }
    Ok(bytes)
}

fn read(path: &Path, password: &SecretString) -> Result<(Document, blake3::Hash), VaultError> {
    let bytes = read_bytes(path)?;
    let plain = decrypt(&bytes, password)?;
    // The parser's message would quote vault content, so it is dropped.
    let document: Document = toml::from_str(&plain).map_err(|_| VaultError::Damaged)?;
    if document.version > FORMAT_VERSION {
        return Err(VaultError::NewerVersion);
    }
    Ok((document, blake3::hash(&bytes)))
}

fn serialize(document: &Document) -> Result<Zeroizing<String>, VaultError> {
    toml::to_string(document)
        .map(Zeroizing::new)
        .map_err(|_| VaultError::Damaged)
}

fn encrypt(
    plain: &str,
    password: &SecretString,
    work_factor: WorkFactor,
) -> Result<Vec<u8>, VaultError> {
    let failed = || VaultError::Io(std::io::Error::other("the vault could not be encrypted"));
    let mut recipient = age::scrypt::Recipient::new(password.clone());
    recipient.set_work_factor(work_factor.0);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .map_err(|_| failed())?;
    let mut output = Vec::new();
    let mut writer = encryptor.wrap_output(&mut output)?;
    writer.write_all(plain.as_bytes())?;
    writer.finish()?;
    // A larger file would be refused when read: never write one.
    if output.len() as u64 > MAX_FILE_BYTES {
        return Err(VaultError::TooLarge);
    }
    Ok(output)
}

fn decrypt(bytes: &[u8], password: &SecretString) -> Result<Zeroizing<String>, VaultError> {
    let mut identity = age::scrypt::Identity::new(password.clone());
    identity.set_max_work_factor(MAX_WORK_FACTOR);
    let decryptor = age::Decryptor::new(bytes).map_err(|_| VaultError::Damaged)?;
    let mut reader = decryptor
        .decrypt(std::iter::once(&identity as &dyn age::Identity))
        .map_err(|error| match error {
            age::DecryptError::DecryptionFailed
            | age::DecryptError::KeyDecryptionFailed
            | age::DecryptError::NoMatchingKeys => VaultError::WrongPassword,
            _ => VaultError::Damaged,
        })?;
    let mut plain = Zeroizing::new(String::new());
    reader
        .read_to_string(&mut plain)
        .map_err(|_| VaultError::Damaged)?;
    Ok(plain)
}
