//! The `FileManagerService` capabilities for the vault (task 0555).

use super::*;
use crate::vault::VaultService;

impl FileManagerService {
    /// The chosen vault file, for a host that restricts which files it serves.
    pub async fn vault_path(&self) -> Option<std::path::PathBuf> {
        self.vault.path().await
    }

    /// Where the vault is and whether it is open.
    pub async fn vault_status(&self) -> fm_transport_dto::VaultStatusDto {
        self.vault.status().await
    }

    /// Whether there is a vault file at a path.
    pub async fn probe_vault_file(
        &self,
        request: fm_transport_dto::VaultPathRequestDto,
    ) -> Result<fm_transport_dto::VaultFileDto, ApplicationError> {
        self.vault.probe(request).await
    }

    /// Makes a new vault and opens it.
    pub async fn create_vault(
        &self,
        request: fm_transport_dto::VaultOpenRequestDto,
    ) -> Result<fm_transport_dto::VaultStatusDto, ApplicationError> {
        self.vault.create(request).await
    }

    /// Opens an existing vault.
    pub async fn unlock_vault(
        &self,
        request: fm_transport_dto::VaultOpenRequestDto,
    ) -> Result<fm_transport_dto::VaultStatusDto, ApplicationError> {
        self.vault.unlock(request).await
    }

    /// Forgets the open vault.
    pub async fn lock_vault(&self) -> fm_transport_dto::VaultStatusDto {
        self.vault.lock().await
    }

    /// Changes the auto-lock time.
    pub async fn set_vault_settings(
        &self,
        request: fm_transport_dto::VaultSettingsRequestDto,
    ) -> Result<fm_transport_dto::VaultStatusDto, ApplicationError> {
        self.vault.set_idle_minutes(request.idle_minutes).await
    }

    /// Takes over changes another program made to the vault file.
    pub async fn reload_vault(&self) -> Result<(), ApplicationError> {
        self.vault.reload().await
    }

    /// Lists the items matching a query.
    pub async fn search_vault_items(
        &self,
        request: fm_transport_dto::VaultSearchRequestDto,
    ) -> Result<fm_transport_dto::VaultItemListDto, ApplicationError> {
        self.vault.search(request.query).await
    }

    /// One item without its secrets.
    pub async fn get_vault_item(
        &self,
        request: fm_transport_dto::VaultItemRequestDto,
    ) -> Result<fm_transport_dto::VaultItemDto, ApplicationError> {
        self.vault.item(request.id).await
    }

    /// Adds or changes an item.
    pub async fn save_vault_item(
        &self,
        request: fm_transport_dto::VaultSaveItemRequestDto,
    ) -> Result<fm_transport_dto::VaultItemDto, ApplicationError> {
        self.vault.save_item(request).await
    }

    /// Removes an item.
    pub async fn delete_vault_item(
        &self,
        request: fm_transport_dto::VaultItemRequestDto,
    ) -> Result<(), ApplicationError> {
        self.vault.delete_item(request.id).await
    }

    /// Hands out one secret.
    pub async fn reveal_vault_secret(
        &self,
        request: fm_transport_dto::VaultRevealRequestDto,
    ) -> Result<fm_transport_dto::VaultSecretDto, ApplicationError> {
        self.vault.reveal(request).await
    }

    /// Marks a recovery code as used or not.
    pub async fn set_vault_recovery_code_used(
        &self,
        request: fm_transport_dto::VaultRecoveryCodeRequestDto,
    ) -> Result<fm_transport_dto::VaultItemDto, ApplicationError> {
        self.vault.set_recovery_code_used(request).await
    }

    /// The current authenticator code of an item.
    pub async fn vault_totp_code(
        &self,
        request: fm_transport_dto::VaultItemRequestDto,
    ) -> Result<fm_transport_dto::VaultTotpCodeDto, ApplicationError> {
        self.vault.totp_code(request.id).await
    }

    /// A new random password.
    pub fn generate_vault_password(
        &self,
        options: fm_transport_dto::VaultPasswordOptionsDto,
    ) -> Result<fm_transport_dto::VaultSecretDto, ApplicationError> {
        VaultService::generate_password(options)
    }

    /// Re-encrypts the open vault under another password.
    pub async fn change_vault_password(
        &self,
        request: fm_transport_dto::VaultChangePasswordRequestDto,
    ) -> Result<(), ApplicationError> {
        self.vault.change_password(request).await
    }

    /// Opens a vault with the password in the key store.
    pub async fn unlock_vault_with_keychain(
        &self,
        request: fm_transport_dto::VaultPathRequestDto,
    ) -> Result<fm_transport_dto::VaultStatusDto, ApplicationError> {
        self.vault.unlock_with_keychain(request).await
    }

    /// Turns key store unlocking on or off.
    pub async fn set_vault_keychain(
        &self,
        request: fm_transport_dto::VaultKeychainRequestDto,
    ) -> Result<fm_transport_dto::VaultStatusDto, ApplicationError> {
        self.vault.set_keychain(request.enabled).await
    }

    /// What importing an export would do.
    pub async fn preview_vault_import(
        &self,
        request: fm_transport_dto::VaultImportRequestDto,
    ) -> Result<fm_transport_dto::VaultImportPreviewDto, ApplicationError> {
        self.vault.preview_import(request).await
    }

    /// Imports an export.
    pub async fn import_into_vault(
        &self,
        request: fm_transport_dto::VaultImportRequestDto,
    ) -> Result<fm_transport_dto::VaultImportResultDto, ApplicationError> {
        self.vault.import(request).await
    }

    /// Lets this host keep vault passwords in the operating system's key store.
    #[must_use]
    pub fn with_vault_key_store(
        mut self,
        key_store: std::sync::Arc<dyn crate::VaultKeyStore>,
    ) -> Self {
        self.vault.set_key_store(key_store);
        self
    }
}
