//! Unlocking through the operating system's key store (task 0557), and changing the master
//! password (task 0556), which has to keep that store right.
//!
//! The store is injected by a host that runs as the person at the machine; a server has none, so a
//! browser client can never read the stored password.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fm_transport_dto::{
    VaultChangePasswordRequestDto, VaultOpenRequestDto, VaultPathRequestDto, VaultStatusDto,
};
use fm_vault::{Vault, VaultError};
use zeroize::Zeroizing;

use super::{Config, VaultService, WRONG_PASSWORD_DELAY, absolute, rejected, vault_error};
use crate::ApplicationError;
use crate::rejection::{Rejection, reason};

/// Why the key store gave no password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStoreError {
    /// The person did not confirm their presence.
    Cancelled,
    /// Nothing is stored for this vault.
    Missing,
    /// The system refused.
    Failed,
}

/// Where a host keeps a vault's master password. All calls block.
pub trait VaultKeyStore: Send + Sync {
    /// Whether this machine can confirm who is asking.
    fn is_available(&self) -> bool;
    /// Keeps the password for the vault file, replacing an earlier one.
    fn store(&self, vault: &Path, password: &str) -> Result<(), KeyStoreError>;
    /// Returns the password after the person has confirmed their presence.
    fn retrieve(&self, vault: &Path) -> Result<Zeroizing<String>, KeyStoreError>;
    /// Forgets the password; nothing stored is a success.
    fn remove(&self, vault: &Path) -> Result<(), KeyStoreError>;
}

fn key_store_error(error: KeyStoreError) -> ApplicationError {
    let (reason, message) = match error {
        KeyStoreError::Cancelled => (reason::VAULT_KEYCHAIN_CANCELLED, "unlocking was cancelled"),
        KeyStoreError::Missing => (
            reason::VAULT_KEYCHAIN_STALE,
            "no usable password is stored; use the master password",
        ),
        KeyStoreError::Failed => (reason::VAULT_KEYCHAIN_FAILED, "the key store refused"),
    };
    rejected(reason, message)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApplicationError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| ApplicationError::Internal)
}

impl VaultService {
    pub(crate) fn set_key_store(&mut self, key_store: Arc<dyn VaultKeyStore>) {
        self.key_store = Some(key_store);
    }

    fn key_store(&self) -> Result<Arc<dyn VaultKeyStore>, ApplicationError> {
        self.key_store
            .as_ref()
            .filter(|store| store.is_available())
            .map(Arc::clone)
            .ok_or_else(|| {
                rejected(
                    reason::VAULT_KEYCHAIN_UNAVAILABLE,
                    "there is no key store for the vault here",
                )
            })
    }

    async fn remember_keychain(&self, path: &Path, enabled: bool) -> Result<(), ApplicationError> {
        let mut state = self.state.lock().await;
        let mut config = Config::clone(&state.config);
        config.keychain.retain(|kept| kept != path);
        if enabled {
            config.keychain.push(path.to_owned());
        }
        self.save_config(&config)?;
        state.config = config;
        Ok(())
    }

    /// Stores or forgets the open (or chosen) vault's password.
    pub(crate) async fn set_keychain(
        &self,
        enabled: bool,
    ) -> Result<VaultStatusDto, ApplicationError> {
        let store = self.key_store()?;
        // Not beside a password change or an unlock, which would leave the wrong one stored.
        let _turn = self.opening.lock().await;
        let path: PathBuf = self.path().await.ok_or_else(super::locked)?;
        let password = if enabled {
            let password = self
                .with_vault(true, |vault| {
                    Ok(Zeroizing::new(vault.password().to_owned()))
                })
                .await?;
            Some(password)
        } else {
            None
        };
        let target = path.clone();
        blocking(move || match password {
            Some(password) => store.store(&target, &password),
            None => store.remove(&target),
        })
        .await?
        .map_err(key_store_error)?;
        self.remember_keychain(&path, enabled).await?;
        Ok(self.status().await)
    }

    /// Opens a vault with the stored password, after the person confirms their presence.
    pub(crate) async fn unlock_with_keychain(
        &self,
        request: VaultPathRequestDto,
    ) -> Result<VaultStatusDto, ApplicationError> {
        let store = self.key_store()?;
        let path = absolute(&request.path)?;
        // Only a vault the person turned this on for: no other path prompts for anything.
        if !self.state.lock().await.config.keychain.contains(&path) {
            return Err(key_store_error(KeyStoreError::Missing));
        }
        let locks = self.state.lock().await.locks;
        let (asked, source) = (path.clone(), Arc::clone(&store));
        let stored = blocking(move || source.retrieve(&asked)).await?;
        let password = match stored {
            Ok(password) => password,
            Err(error) => {
                if error == KeyStoreError::Missing {
                    self.remember_keychain(&path, false).await?;
                }
                return Err(key_store_error(error));
            }
        };
        let opened = self
            .open_with(
                VaultOpenRequestDto {
                    path: request.path,
                    password: password.as_str().to_owned(),
                },
                Vault::open,
                locks,
            )
            .await;
        match opened {
            Err(ApplicationError::Rejected(Rejection { reason, .. }))
                if reason == reason::VAULT_WRONG_PASSWORD =>
            {
                // Changed elsewhere since it was stored.
                let target = path.clone();
                let _ = blocking(move || store.remove(&target)).await?;
                self.remember_keychain(&path, false).await?;
                Err(key_store_error(KeyStoreError::Missing))
            }
            other => other,
        }
    }

    /// Re-encrypts the open vault under another password.
    pub(crate) async fn change_password(
        &self,
        request: VaultChangePasswordRequestDto,
    ) -> Result<(), ApplicationError> {
        // Shares the turn with unlocking, so guesses at the current password are as slow.
        let _turn = self.opening.lock().await;
        let new = Zeroizing::new(request.new_password);
        let current = Zeroizing::new(request.current_password);
        let kept = new.clone();
        let changed = self
            .with_vault(true, move |vault| {
                match vault.change_password(&current, &new) {
                    Ok(()) => Ok(Ok(())),
                    Err(VaultError::WrongPassword) => Ok(Err(VaultError::WrongPassword)),
                    Err(error) => Err(vault_error(error)),
                }
            })
            .await?;
        if let Err(error) = changed {
            tokio::time::sleep(WRONG_PASSWORD_DELAY).await;
            return Err(vault_error(error));
        }
        self.update_stored_password(kept).await;
        Ok(())
    }

    /// Keeps the key store in step; a stale entry is turned off instead.
    async fn update_stored_password(&self, password: Zeroizing<String>) {
        let (Some(store), Some(path)) = (self.key_store.clone(), self.path().await) else {
            return;
        };
        if !self.state.lock().await.config.keychain.contains(&path) {
            return;
        }
        let target = path.clone();
        let updated = blocking(move || {
            store.store(&target, &password).inspect_err(|_| {
                let _ = store.remove(&target);
            })
        })
        .await;
        if !matches!(updated, Ok(Ok(()))) {
            // The password did change; the person unlocks by typing it next time.
            let _ = self.remember_keychain(&path, false).await;
        }
    }
}
