//! Unlocking, creating and locking Cryptomator vaults (task 0535). The cleartext is served by
//! [`VaultProvider`]; this capability owns consent to it: passphrases, remembered keys, and when
//! keys are dropped.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use data_encoding::BASE64;
use fm_credentials::{CredentialRef, CredentialStore, SecretMaterial, StoreCredentialRequest};
use fm_domain::Location;
use fm_events::{BackendEventPayload, EventAudience, EventBus, LocationPayload};
use fm_transport_dto::{
    EncryptedFolderCreatedDto, EncryptedFolderDto, EncryptedFolderInspectionDto,
    EncryptedFolderOpenRequestDto, EncryptedFolderPassphraseRequestDto, EncryptedFoldersDto,
};
use fm_vfs::VfsError;
use fm_vfs_vault::{MasterKeys, VaultProvider};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::ApplicationError;
use crate::rejection::{Rejection, reason};

const DEFAULT_IDLE_MINUTES: u32 = 15;
/// How often idle vaults are looked for.
const TICK: Duration = Duration::from_secs(20);
/// A tick this late means the computer slept.
const SLEPT: Duration = Duration::from_secs(90);

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    idle_minutes: Option<u32>,
    /// Folder URI to the credential holding its keys.
    remembered: BTreeMap<String, String>,
    /// Folders seen to hold a vault.
    known: BTreeSet<String>,
}

pub(crate) struct EncryptedFolderService {
    provider: Arc<VaultProvider>,
    credentials: Arc<dyn CredentialStore>,
    events: EventBus,
    config_path: PathBuf,
    config: Arc<Mutex<Config>>,
    watching: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

fn rejected(reason: &'static str, message: &str) -> ApplicationError {
    ApplicationError::Rejected(Rejection::new(reason, message))
}

/// Passphrase and vault state failures get their own reasons; the rest is an ordinary VFS error.
fn folder_error(error: VfsError) -> ApplicationError {
    match error {
        VfsError::AuthenticationFailed { .. } => rejected(
            reason::ENCRYPTED_FOLDER_WRONG_SECRET,
            "the passphrase or recovery key is wrong",
        ),
        VfsError::AlreadyExists { .. } => rejected(
            reason::ENCRYPTED_FOLDER_UNAVAILABLE,
            "this folder already holds a vault",
        ),
        VfsError::NotFound { .. } => rejected(
            reason::ENCRYPTED_FOLDER_UNAVAILABLE,
            "this folder holds no vault",
        ),
        other => other.into(),
    }
}

fn payload(location: &Location) -> LocationPayload {
    LocationPayload {
        provider_id: location.provider_id.clone(),
        uri: location.uri.clone(),
    }
}

fn announce(events: &EventBus, locked: Vec<(Location, Location)>) {
    for (location, folder) in locked {
        events.publish(
            EventAudience::Global,
            BackendEventPayload::EncryptedFolderLocked {
                location: payload(&location),
                folder: payload(&folder),
            },
        );
    }
}

fn read_config(path: &Path) -> Config {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn require_passphrase(passphrase: &str) -> Result<(), ApplicationError> {
    if passphrase.chars().count() < 8 {
        return Err(ApplicationError::InvalidRequest(
            "a vault passphrase needs at least 8 characters".to_owned(),
        ));
    }
    Ok(())
}

impl EncryptedFolderService {
    pub(crate) fn new(
        settings_directory: &Path,
        provider: Arc<VaultProvider>,
        credentials: Arc<dyn CredentialStore>,
        events: EventBus,
    ) -> Self {
        let config_path = settings_directory.join("encrypted-folders.json");
        Self {
            provider,
            credentials,
            events,
            config: Arc::new(Mutex::new(read_config(&config_path))),
            config_path,
            watching: Mutex::new(None),
        }
    }

    fn with_config<T>(&self, use_config: impl FnOnce(&mut Config) -> T) -> T {
        use_config(&mut self.config.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Writes the settings; they hold no secrets.
    fn save(&self) -> Result<(), ApplicationError> {
        let bytes = self.with_config(|config| serde_json::to_vec_pretty(config));
        let temporary = self.config_path.with_extension("json.tmp");
        bytes
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&temporary, bytes))
            .and_then(|()| std::fs::rename(&temporary, &self.config_path))
            .map_err(|_| ApplicationError::Internal)
    }

    pub(crate) fn status(&self) -> EncryptedFoldersDto {
        let unlocked = self
            .provider
            .unlocked()
            .into_iter()
            .map(|(location, folder)| EncryptedFolderDto {
                location: location.into(),
                folder: folder.into(),
            })
            .collect();
        self.with_config(|config| EncryptedFoldersDto {
            unlocked,
            remembered: config.remembered.keys().cloned().collect(),
            known: config.known.iter().cloned().collect(),
            idle_minutes: config.idle_minutes.unwrap_or(DEFAULT_IDLE_MINUTES),
        })
    }

    pub(crate) fn set_idle_minutes(&self, minutes: u32) -> Result<(), ApplicationError> {
        if !(1..=240).contains(&minutes) {
            return Err(ApplicationError::InvalidRequest(
                "the idle time is 1 to 240 minutes".to_owned(),
            ));
        }
        self.with_config(|config| config.idle_minutes = Some(minutes));
        self.save()
    }

    /// Keeps `folder` in the list of folders shown as vaults. Failing only costs the icon.
    fn note_vault(&self, folder: &Location) {
        if self.with_config(|config| config.known.insert(folder.uri.clone())) {
            let _ = self.save();
        }
    }

    pub(crate) async fn inspect(
        &self,
        folder: Location,
    ) -> Result<EncryptedFolderInspectionDto, ApplicationError> {
        let vault_folder = self.provider.vault_folder(&folder).await?;
        if let Some(found) = &vault_folder {
            self.note_vault(found);
        }
        Ok(EncryptedFolderInspectionDto {
            empty: self.provider.is_empty(&folder).await?,
            vault_folder: vault_folder.map(Into::into),
        })
    }

    /// Where a new vault goes: an empty folder, or a new one, outside any other vault. Files
    /// already beside a vault would stay readable while looking like part of it.
    async fn new_vault_folder(
        &self,
        folder: Location,
        name: Option<&str>,
    ) -> Result<Location, ApplicationError> {
        match self.provider.vault_folder(&folder).await? {
            Some(found) if found == folder && name.is_none() => {
                return Err(folder_error(VfsError::AlreadyExists {
                    location: folder.uri,
                }));
            }
            Some(_) => {
                return Err(rejected(
                    reason::ENCRYPTED_FOLDER_NESTED,
                    "a vault cannot be made inside another vault",
                ));
            }
            None => {}
        }
        match name {
            Some(name) => Ok(self.provider.new_folder(&folder, name).await?),
            None if self.provider.is_empty(&folder).await? => Ok(folder),
            None => Err(rejected(
                reason::ENCRYPTED_FOLDER_NOT_EMPTY,
                "a vault needs an empty folder",
            )),
        }
    }

    /// Locks idle vaults, and every vault when the clock shows the computer slept.
    fn watch(&self) {
        let mut watching = self.watching.lock().unwrap_or_else(PoisonError::into_inner);
        if watching.is_some() {
            return;
        }
        let provider = Arc::clone(&self.provider);
        let config = Arc::clone(&self.config);
        let events = self.events.clone();
        *watching = Some(tokio::spawn(async move {
            let mut last = SystemTime::now();
            loop {
                tokio::time::sleep(TICK).await;
                let now = SystemTime::now();
                let slept = now.duration_since(last).is_ok_and(|gap| gap > SLEPT);
                last = now;
                let minutes = config
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .idle_minutes
                    .unwrap_or(DEFAULT_IDLE_MINUTES);
                let locked = if slept {
                    provider.lock_all()
                } else {
                    provider.lock_idle(Duration::from_secs(u64::from(minutes) * 60))
                };
                announce(&events, locked);
            }
        }));
    }

    async fn remembered_keys(&self, folder: &Location) -> Result<MasterKeys, ApplicationError> {
        let missing = || {
            rejected(
                reason::ENCRYPTED_FOLDER_WRONG_SECRET,
                "no keys are remembered for this vault",
            )
        };
        let reference = self
            .with_config(|config| config.remembered.get(&folder.uri).cloned())
            .ok_or_else(missing)?;
        let credential = self
            .credentials
            .resolve(&reference.parse::<CredentialRef>().map_err(|_| missing())?)
            .await
            .map_err(|_| missing())?;
        let SecretMaterial::Password { password } = credential.secret else {
            return Err(missing());
        };
        let raw = Zeroizing::new(BASE64.decode(password.as_bytes()).map_err(|_| missing())?);
        let raw: &[u8; 64] = raw.as_slice().try_into().map_err(|_| missing())?;
        Ok(MasterKeys::from_raw(raw))
    }

    async fn forget(&self, folder: &Location) -> Result<(), ApplicationError> {
        if let Some(reference) = self.with_config(|config| config.remembered.remove(&folder.uri)) {
            // Already gone from the store is as good as deleted.
            if let Ok(reference) = reference.parse::<CredentialRef>() {
                let _ = self.credentials.delete(&reference).await;
            }
            self.save()?;
        }
        Ok(())
    }

    async fn remember(
        &self,
        folder: &Location,
        location: &Location,
    ) -> Result<(), ApplicationError> {
        let Some(raw) = self.provider.keys(location) else {
            return Ok(());
        };
        self.forget(folder).await?;
        let secret = SecretMaterial::Password {
            password: Zeroizing::new(BASE64.encode(raw.as_ref())),
        };
        let reference = self
            .credentials
            .store(StoreCredentialRequest::new(
                format!("Procyon encrypted folder {}", folder.uri),
                secret,
            ))
            .await
            .map_err(|_| ApplicationError::Internal)?;
        self.with_config(|config| {
            config
                .remembered
                .insert(folder.uri.clone(), reference.to_string());
        });
        self.save()
    }

    pub(crate) async fn unlock(
        &self,
        request: EncryptedFolderOpenRequestDto,
    ) -> Result<EncryptedFolderDto, ApplicationError> {
        let folder = Location::from(request.folder);
        let location = match request.passphrase.map(Zeroizing::new) {
            Some(passphrase) => {
                let location = self
                    .provider
                    .unlock(&folder, &passphrase)
                    .await
                    .map_err(folder_error)?;
                if request.remember {
                    self.remember(&folder, &location).await?;
                } else {
                    self.forget(&folder).await?;
                }
                location
            }
            None => {
                let keys = self.remembered_keys(&folder).await?;
                self.provider
                    .unlock_with_keys(&folder, keys)
                    .await
                    .map_err(folder_error)?
            }
        };
        self.note_vault(&folder);
        self.watch();
        Ok(EncryptedFolderDto {
            location: location.into(),
            folder: folder.into(),
        })
    }

    pub(crate) async fn create(
        &self,
        request: EncryptedFolderOpenRequestDto,
    ) -> Result<EncryptedFolderCreatedDto, ApplicationError> {
        let folder = Location::from(request.folder);
        let passphrase = Zeroizing::new(request.passphrase.unwrap_or_default());
        require_passphrase(&passphrase)?;
        let folder = self
            .new_vault_folder(folder, request.name.as_deref())
            .await?;
        let recovery_key = self
            .provider
            .create(&folder, &passphrase)
            .await
            .map_err(folder_error)?;
        let location = self
            .provider
            .unlock(&folder, &passphrase)
            .await
            .map_err(folder_error)?;
        if request.remember {
            self.remember(&folder, &location).await?;
        }
        self.note_vault(&folder);
        self.watch();
        Ok(EncryptedFolderCreatedDto {
            location: location.into(),
            recovery_key: recovery_key.to_string(),
        })
    }

    pub(crate) async fn change_passphrase(
        &self,
        request: EncryptedFolderPassphraseRequestDto,
    ) -> Result<(), ApplicationError> {
        let folder = Location::from(request.folder);
        let next = Zeroizing::new(request.next);
        require_passphrase(&next)?;
        match (request.current, request.recovery_key) {
            (Some(current), None) => {
                let current = Zeroizing::new(current);
                self.provider
                    .change_passphrase(&folder, &current, &next)
                    .await
            }
            (None, Some(recovery_key)) => {
                let recovery_key = Zeroizing::new(recovery_key);
                self.provider
                    .reset_passphrase(&folder, &recovery_key, &next)
                    .await
            }
            _ => {
                return Err(ApplicationError::InvalidRequest(
                    "give either the current passphrase or the recovery key".to_owned(),
                ));
            }
        }
        .map_err(folder_error)
    }

    pub(crate) fn lock(&self, location: Location) {
        let folder = self.provider.folder_of(&location);
        if self.provider.lock(&location)
            && let Some(folder) = folder
        {
            announce(&self.events, vec![(location, folder)]);
        }
    }
}

impl Drop for EncryptedFolderService {
    fn drop(&mut self) {
        if let Some(watching) = self
            .watching
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            watching.abort();
        }
    }
}
