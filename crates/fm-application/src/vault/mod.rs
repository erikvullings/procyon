//! The vault capability (task 0555). The unlocked vault lives here, in the backend: hosts get item
//! lists and details without secrets and ask for one secret at a time. It locks itself after a
//! time without use, and is gone when the process ends.
//!
//! Nothing here is offered to the assistants, indexed, or published as an event.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use fm_transport_dto::{
    VaultFieldDto, VaultFieldSpecDto, VaultFileDto, VaultItemDto, VaultItemListDto,
    VaultItemSummaryDto, VaultItemTypeDto, VaultOpenRequestDto, VaultPasswordOptionsDto,
    VaultPathRequestDto, VaultRecoveryCodeRequestDto, VaultRevealRequestDto,
    VaultSaveItemRequestDto, VaultSecretDto, VaultSecretTargetDto, VaultStatusDto,
    VaultTotpCodeDto, VaultTotpDto,
};
use fm_vault::{
    CustomDraft, ITEM_TYPES, Item, ItemDraft, PasswordOptions, Vault, VaultError, WorkFactor,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::time::Instant;
use uuid::Uuid;

use crate::ApplicationError;
use crate::rejection::{Rejection, reason};

#[cfg(test)]
mod tests;

mod import;
mod key_store;

pub use key_store::{KeyStoreError, VaultKeyStore};

const DEFAULT_IDLE_MINUTES: u32 = 5;
const MAX_IDLE_MINUTES: u32 = 240;
const CONFIG_FILE: &str = "vault.json";
const WRONG_PASSWORD_DELAY: Duration = Duration::from_secs(1);

/// What is remembered between runs: never anything from inside the vault.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    path: Option<PathBuf>,
    idle_minutes: u32,
    /// Vault files whose master password is in the operating system's key store.
    keychain: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            path: None,
            idle_minutes: DEFAULT_IDLE_MINUTES,
            keychain: Vec::new(),
        }
    }
}

struct Session {
    vault: Vault,
    last_used: Instant,
    /// The same moment by the wall clock: the monotonic one stands still while the computer
    /// sleeps.
    last_used_wall: SystemTime,
    /// Tells this unlock apart from a later one, for its auto-lock timer.
    id: Uuid,
}

struct State {
    config: Config,
    session: Option<Session>,
    /// Counts explicit locks, so an unlock still deriving its key cannot undo one.
    locks: u64,
}

impl State {
    fn idle_timeout(&self) -> Duration {
        Duration::from_secs(u64::from(self.config.idle_minutes) * 60)
    }

    fn lock_if_idle(&mut self) {
        let timeout = self.idle_timeout();
        if self.session.as_ref().is_some_and(|session| {
            session.last_used.elapsed() >= timeout
                || session
                    .last_used_wall
                    .elapsed()
                    .is_ok_and(|elapsed| elapsed >= timeout)
        }) {
            self.session = None;
        }
    }

    /// The open vault. `used` restarts the idle time; polling a code does not.
    fn vault(&mut self, used: bool) -> Result<&mut Vault, ApplicationError> {
        self.lock_if_idle();
        let session = self.session.as_mut().ok_or_else(locked)?;
        if used {
            session.last_used = Instant::now();
            session.last_used_wall = SystemTime::now();
        }
        Ok(&mut session.vault)
    }
}

/// Owns the unlocked vault and the choice of vault file.
pub(crate) struct VaultService {
    config_path: PathBuf,
    suggested_path: Option<PathBuf>,
    work_factor: WorkFactor,
    state: Arc<Mutex<State>>,
    /// One key derivation at a time: each takes hundreds of megabytes, and a failed one holds
    /// the turn a little longer against guessing.
    opening: Mutex<()>,
    /// Only a host running as the person has one.
    key_store: Option<Arc<dyn VaultKeyStore>>,
}

impl VaultService {
    pub(crate) fn new(settings_directory: &Path, suggested_path: Option<PathBuf>) -> Self {
        Self::with_work_factor(settings_directory, suggested_path, WorkFactor::STANDARD)
    }

    fn with_work_factor(
        settings_directory: &Path,
        suggested_path: Option<PathBuf>,
        work_factor: WorkFactor,
    ) -> Self {
        let config_path = settings_directory.join(CONFIG_FILE);
        // A damaged file only loses the choice of vault file, which the person can make again.
        let mut config: Config = std::fs::read(&config_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        config.idle_minutes = config.idle_minutes.clamp(1, MAX_IDLE_MINUTES);
        Self {
            config_path,
            suggested_path,
            work_factor,
            state: Arc::new(Mutex::new(State {
                config,
                session: None,
                locks: 0,
            })),
            opening: Mutex::new(()),
            key_store: None,
        }
    }

    /// The chosen vault file, for a host that restricts which files it serves.
    pub(crate) async fn path(&self) -> Option<PathBuf> {
        self.state.lock().await.config.path.clone()
    }

    pub(crate) async fn status(&self) -> VaultStatusDto {
        let mut state = self.state.lock().await;
        state.lock_if_idle();
        let path = state.config.path.clone();
        let keychain_available = self
            .key_store
            .as_ref()
            .is_some_and(|store| store.is_available());
        VaultStatusDto {
            keychain_available,
            keychain_enabled: keychain_available
                && path
                    .as_ref()
                    .is_some_and(|path| state.config.keychain.contains(path)),
            exists: path.as_deref().is_some_and(Path::is_file),
            path: path.map(|path| path.display().to_string()),
            suggested_path: self
                .suggested_path
                .as_ref()
                .map(|path| path.display().to_string()),
            unlocked: state.session.is_some(),
            idle_minutes: state.config.idle_minutes,
            item_types: item_types(),
        }
    }

    pub(crate) async fn probe(
        &self,
        request: VaultPathRequestDto,
    ) -> Result<VaultFileDto, ApplicationError> {
        let path = absolute(&request.path)?;
        let exists = tokio::task::spawn_blocking(move || path.is_file())
            .await
            .map_err(|_| ApplicationError::Internal)?;
        Ok(VaultFileDto { exists })
    }

    pub(crate) async fn create(
        &self,
        request: VaultOpenRequestDto,
    ) -> Result<VaultStatusDto, ApplicationError> {
        let locks = self.state.lock().await.locks;
        self.open_with(request, Vault::create, locks).await
    }

    pub(crate) async fn unlock(
        &self,
        request: VaultOpenRequestDto,
    ) -> Result<VaultStatusDto, ApplicationError> {
        let locks = self.state.lock().await.locks;
        self.open_with(request, Vault::open, locks).await
    }

    async fn open_with(
        &self,
        request: VaultOpenRequestDto,
        open: fn(PathBuf, &str, WorkFactor) -> Result<Vault, VaultError>,
        // The count of locks when the person asked: a later one wins.
        locks: u64,
    ) -> Result<VaultStatusDto, ApplicationError> {
        let path = absolute(&request.path)?;
        let (password, work_factor) = (request.password, self.work_factor);
        let chosen = path.clone();
        let _turn = self.opening.lock().await;
        let opened = tokio::task::spawn_blocking(move || {
            let password = zeroize::Zeroizing::new(password);
            open(chosen, &password, work_factor)
        })
        .await
        .map_err(|_| ApplicationError::Internal)?;
        let vault = match opened {
            Ok(vault) => vault,
            Err(error) => {
                if matches!(error, VaultError::WrongPassword) {
                    tokio::time::sleep(WRONG_PASSWORD_DELAY).await;
                }
                return Err(vault_error(error));
            }
        };

        let id = Uuid::new_v4();
        {
            let mut state = self.state.lock().await;
            let config = Config {
                path: Some(path),
                ..state.config.clone()
            };
            self.save_config(&config)?;
            state.config = config;
            if state.locks == locks {
                state.session = Some(Session {
                    vault,
                    last_used: Instant::now(),
                    last_used_wall: SystemTime::now(),
                    id,
                });
            }
        }
        tokio::spawn(lock_when_idle(Arc::downgrade(&self.state), id));
        Ok(self.status().await)
    }

    pub(crate) async fn lock(&self) -> VaultStatusDto {
        {
            let mut state = self.state.lock().await;
            state.session = None;
            state.locks += 1;
        }
        self.status().await
    }

    pub(crate) async fn set_idle_minutes(
        &self,
        idle_minutes: u32,
    ) -> Result<VaultStatusDto, ApplicationError> {
        {
            let mut state = self.state.lock().await;
            state.config.idle_minutes = idle_minutes.clamp(1, MAX_IDLE_MINUTES);
            self.save_config(&state.config)?;
        }
        Ok(self.status().await)
    }

    fn save_config(&self, config: &Config) -> Result<(), ApplicationError> {
        let failed = |_| {
            rejected(
                reason::VAULT_FILE_FAILED,
                "the vault choice could not be saved",
            )
        };
        if let Some(parent) = self.config_path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let bytes = serde_json::to_vec_pretty(config).map_err(|_| ApplicationError::Internal)?;
        std::fs::write(&self.config_path, bytes).map_err(failed)
    }

    /// Runs `work` on the open vault off the async threads: saving derives the key again.
    async fn with_vault<T: Send + 'static>(
        &self,
        used: bool,
        work: impl FnOnce(&mut Vault) -> Result<T, ApplicationError> + Send + 'static,
    ) -> Result<T, ApplicationError> {
        let mut state = Arc::clone(&self.state).lock_owned().await;
        tokio::task::spawn_blocking(move || work(state.vault(used)?))
            .await
            .map_err(|_| ApplicationError::Internal)?
    }

    /// Takes over changes another program made to the file.
    pub(crate) async fn reload(&self) -> Result<(), ApplicationError> {
        self.with_vault(true, |vault| vault.reload().map_err(vault_error))
            .await
    }

    pub(crate) async fn search(&self, query: String) -> Result<VaultItemListDto, ApplicationError> {
        self.with_vault(true, move |vault| {
            Ok(VaultItemListDto {
                items: vault.search(&query).into_iter().map(summary).collect(),
            })
        })
        .await
    }

    pub(crate) async fn item(&self, id: Uuid) -> Result<VaultItemDto, ApplicationError> {
        self.with_vault(true, move |vault| detail_of(vault, id))
            .await
    }

    pub(crate) async fn save_item(
        &self,
        request: VaultSaveItemRequestDto,
    ) -> Result<VaultItemDto, ApplicationError> {
        let draft = draft(request)?;
        self.with_vault(true, move |vault| {
            let id = vault.save_item(draft).map_err(vault_error)?;
            detail_of(vault, id)
        })
        .await
    }

    pub(crate) async fn delete_item(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.with_vault(true, move |vault| {
            vault.delete_item(id).map_err(vault_error)
        })
        .await
    }

    pub(crate) async fn set_recovery_code_used(
        &self,
        request: VaultRecoveryCodeRequestDto,
    ) -> Result<VaultItemDto, ApplicationError> {
        self.with_vault(true, move |vault| {
            vault
                .set_recovery_code_used(request.id, request.index as usize, request.used)
                .map_err(vault_error)?;
            detail_of(vault, request.id)
        })
        .await
    }

    pub(crate) async fn reveal(
        &self,
        request: VaultRevealRequestDto,
    ) -> Result<VaultSecretDto, ApplicationError> {
        self.with_vault(true, move |vault| {
            let item = vault.item(request.id).ok_or(ApplicationError::NotFound)?;
            let value = match &request.target {
                VaultSecretTargetDto::Field { name } => item.field(name).map(str::to_owned),
                VaultSecretTargetDto::Custom { name } => item
                    .custom
                    .iter()
                    .find(|field| &field.name == name)
                    .map(|field| field.value.clone()),
                VaultSecretTargetDto::TotpSecret => {
                    item.totp.as_ref().map(|totp| totp.secret.clone())
                }
                VaultSecretTargetDto::RecoveryCode { index } => item
                    .recovery_codes
                    .get(*index as usize)
                    .map(|code| code.code.clone()),
            }
            .ok_or(ApplicationError::NotFound)?;
            Ok(VaultSecretDto { value })
        })
        .await
    }

    pub(crate) async fn totp_code(&self, id: Uuid) -> Result<VaultTotpCodeDto, ApplicationError> {
        let now = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| ApplicationError::Internal)?
            .as_secs();
        self.with_vault(false, move |vault| {
            let totp = vault
                .item(id)
                .and_then(|item| item.totp.as_ref())
                .ok_or(ApplicationError::NotFound)?;
            let code = totp.code_at(now).map_err(vault_error)?;
            Ok(VaultTotpCodeDto {
                code: code.code,
                remaining_seconds: code.remaining_seconds,
                period_seconds: totp.period,
            })
        })
        .await
    }

    pub(crate) fn generate_password(
        options: VaultPasswordOptionsDto,
    ) -> Result<VaultSecretDto, ApplicationError> {
        fm_vault::generate_password(&PasswordOptions {
            length: options.length as usize,
            lowercase: options.lowercase,
            uppercase: options.uppercase,
            digits: options.digits,
            symbols: options.symbols,
            avoid_look_alikes: options.avoid_look_alikes,
        })
        .map(|value| VaultSecretDto { value })
        .map_err(vault_error)
    }
}

/// Drops the unlocked vault once it has not been used for the idle time, even if nothing asks.
async fn lock_when_idle(state: std::sync::Weak<Mutex<State>>, id: Uuid) {
    loop {
        let wake = {
            let Some(state) = state.upgrade() else { return };
            let mut state = state.lock().await;
            state.lock_if_idle();
            let timeout = state.idle_timeout();
            match &state.session {
                Some(session) if session.id == id => session.last_used + timeout,
                _ => return,
            }
        };
        // Wake at least every half minute, so a shorter idle time chosen meanwhile applies.
        tokio::time::sleep_until(wake.min(Instant::now() + Duration::from_secs(30))).await;
    }
}

fn rejected(reason: &str, message: &str) -> ApplicationError {
    ApplicationError::Rejected(Rejection::new(reason, message))
}

fn locked() -> ApplicationError {
    rejected(reason::VAULT_LOCKED, "the vault is locked")
}

fn vault_error(error: VaultError) -> ApplicationError {
    let reason = match error {
        VaultError::NotFound => return ApplicationError::NotFound,
        VaultError::WrongPassword => reason::VAULT_WRONG_PASSWORD,
        VaultError::EmptyPassword => reason::VAULT_EMPTY_PASSWORD,
        VaultError::AlreadyExists => reason::VAULT_EXISTS,
        VaultError::Missing => reason::VAULT_MISSING,
        VaultError::Damaged | VaultError::NewerVersion => reason::VAULT_DAMAGED,
        VaultError::ChangedOnDisk => reason::VAULT_CHANGED_ON_DISK,
        VaultError::InvalidItem => reason::VAULT_INVALID_ITEM,
        VaultError::InvalidTotp => reason::VAULT_INVALID_TOTP,
        VaultError::DuplicateField => reason::VAULT_DUPLICATE_FIELD,
        VaultError::ItemChanged => reason::VAULT_ITEM_CHANGED,
        VaultError::InvalidPasswordOptions => reason::VAULT_INVALID_PASSWORD_OPTIONS,
        VaultError::Io(_) => reason::VAULT_FILE_FAILED,
        VaultError::TooLarge => reason::VAULT_TOO_LARGE,
        VaultError::UnknownImport => reason::VAULT_IMPORT_UNKNOWN,
        VaultError::EncryptedImport => reason::VAULT_IMPORT_ENCRYPTED,
    };
    ApplicationError::Rejected(Rejection::new(reason, error.to_string()))
}

fn absolute(path: &str) -> Result<PathBuf, ApplicationError> {
    let path = PathBuf::from(path.trim());
    if !path.is_absolute() {
        return Err(rejected(
            reason::VAULT_PATH_INVALID,
            "the vault file needs an absolute path",
        ));
    }
    Ok(path)
}

fn item_types() -> Vec<VaultItemTypeDto> {
    ITEM_TYPES
        .iter()
        .map(|item_type| VaultItemTypeDto {
            kind: item_type.kind.to_owned(),
            fields: item_type
                .fields
                .iter()
                .map(|field| VaultFieldSpecDto {
                    name: field.name.to_owned(),
                    secret: field.secret,
                    multiline: field.multiline,
                })
                .collect(),
        })
        .collect()
}

/// The first open value that tells two items apart.
fn summary(item: &Item) -> VaultItemSummaryDto {
    let subtitle = [
        "username", "urls", "host", "ssid", "service", "software", "holder", "document",
    ]
    .into_iter()
    .find_map(|name| item.field(name))
    .and_then(|value| value.lines().next())
    .or_else(|| item.totp.as_ref().map(|totp| totp.account.as_str()))
    .unwrap_or_default()
    .to_owned();
    VaultItemSummaryDto {
        id: item.id,
        kind: item.kind.clone(),
        title: item.title.clone(),
        subtitle,
        has_code: item.totp.is_some() || !item.recovery_codes.is_empty(),
        tags: item.tags.clone(),
    }
}

fn field_dto(name: &str, secret: bool, multiline: bool, value: Option<&str>) -> VaultFieldDto {
    VaultFieldDto {
        name: name.to_owned(),
        secret,
        multiline,
        value: value.filter(|_| !secret).map(str::to_owned),
        is_set: value.is_some_and(|value| !value.is_empty()),
    }
}

fn detail_of(vault: &Vault, id: Uuid) -> Result<VaultItemDto, ApplicationError> {
    let item = vault.item(id).ok_or(ApplicationError::NotFound)?;
    let specs = ITEM_TYPES
        .iter()
        .find(|item_type| item_type.kind == item.kind)
        .map_or(&[][..], |item_type| item_type.fields);
    let mut fields: Vec<VaultFieldDto> = specs
        .iter()
        .map(|spec| {
            field_dto(
                spec.name,
                spec.secret,
                spec.multiline,
                item.field(spec.name),
            )
        })
        .collect();
    // Fields a newer version wrote are listed too, hidden.
    fields.extend(
        item.fields
            .iter()
            .filter(|(name, _)| !specs.iter().any(|spec| spec.name == name.as_str()))
            .map(|(name, value)| field_dto(name, true, false, Some(value))),
    );
    Ok(VaultItemDto {
        id: item.id,
        kind: item.kind.clone(),
        title: item.title.clone(),
        tags: item.tags.clone(),
        notes: item.notes.clone(),
        created: item.created.to_rfc3339(),
        modified: item.modified.to_rfc3339(),
        fields,
        custom: item
            .custom
            .iter()
            .map(|field| field_dto(&field.name, field.secret, false, Some(&field.value)))
            .collect(),
        totp: item.totp.as_ref().map(|totp| VaultTotpDto {
            issuer: totp.issuer.clone(),
            account: totp.account.clone(),
        }),
        recovery_codes_used: item.recovery_codes.iter().map(|code| code.used).collect(),
    })
}

fn draft(request: VaultSaveItemRequestDto) -> Result<ItemDraft, ApplicationError> {
    let expected_modified = request
        .expected_modified
        .as_deref()
        .map(chrono::DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(|_| ApplicationError::InvalidRequest("expectedModified is not a time".to_owned()))?
        .map(|time| time.to_utc());
    Ok(ItemDraft {
        expected_modified,
        id: request.id,
        kind: request.kind,
        title: request.title,
        tags: request.tags,
        notes: request.notes,
        fields: request.fields,
        custom: request
            .custom
            .into_iter()
            .map(|field| CustomDraft {
                name: field.name,
                value: field.value,
                secret: field.secret,
            })
            .collect(),
        totp: request.totp,
        recovery_codes: request.recovery_codes,
    })
}
