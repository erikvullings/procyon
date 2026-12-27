//! The `FileManagerService` capabilities for Cryptomator vaults (task 0535).

use fm_transport_dto::{
    EncryptedFolderCreatedDto, EncryptedFolderDto, EncryptedFolderInspectionDto,
    EncryptedFolderOpenRequestDto, EncryptedFolderPassphraseRequestDto, EncryptedFoldersDto,
};

use super::*;

impl FileManagerService {
    /// What is unlocked, what is remembered, and the idle time.
    pub fn encrypted_folders(&self) -> EncryptedFoldersDto {
        self.encrypted_folders.status()
    }

    /// Whether a folder is, or lies in, a vault, and whether one could be made in it.
    pub async fn inspect_encrypted_folder(
        &self,
        request: fm_transport_dto::EncryptedFolderInspectRequestDto,
    ) -> Result<EncryptedFolderInspectionDto, ApplicationError> {
        self.encrypted_folders.inspect(request.folder.into()).await
    }

    /// Opens the vault in a folder.
    pub async fn unlock_encrypted_folder(
        &self,
        request: EncryptedFolderOpenRequestDto,
    ) -> Result<EncryptedFolderDto, ApplicationError> {
        self.encrypted_folders.unlock(request).await
    }

    /// Makes a vault in a folder and opens it.
    pub async fn create_encrypted_folder(
        &self,
        request: EncryptedFolderOpenRequestDto,
    ) -> Result<EncryptedFolderCreatedDto, ApplicationError> {
        self.encrypted_folders.create(request).await
    }

    /// Sets a new vault passphrase.
    pub async fn change_encrypted_folder_passphrase(
        &self,
        request: EncryptedFolderPassphraseRequestDto,
    ) -> Result<(), ApplicationError> {
        self.encrypted_folders.change_passphrase(request).await
    }

    /// Drops a vault's keys.
    pub fn lock_encrypted_folder(
        &self,
        location: fm_transport_dto::LocationDto,
    ) -> EncryptedFoldersDto {
        self.encrypted_folders.lock(location.into());
        self.encrypted_folders.status()
    }

    /// Sets how long an unused vault stays open.
    pub fn set_encrypted_folder_idle_minutes(
        &self,
        minutes: u32,
    ) -> Result<EncryptedFoldersDto, ApplicationError> {
        self.encrypted_folders.set_idle_minutes(minutes)?;
        Ok(self.encrypted_folders.status())
    }
}
