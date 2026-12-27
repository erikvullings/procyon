//! Cryptomator vaults opened as locations (task 0535). Requests carry passphrases, so they have
//! no `Debug`.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// One unlocked vault.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderDto {
    /// The `vault://` location showing the cleartext.
    pub location: LocationDto,
    /// The folder holding the vault.
    pub folder: LocationDto,
}

/// What is unlocked, and when vaults lock themselves.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFoldersDto {
    /// The unlocked vaults.
    pub unlocked: Vec<EncryptedFolderDto>,
    /// Folders whose keys this device remembers.
    pub remembered: Vec<String>,
    /// Folders seen to hold a vault, to show them as such.
    pub known: Vec<String>,
    /// Minutes of disuse before a vault locks.
    pub idle_minutes: u32,
}

/// Opens or creates the vault in a folder.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderOpenRequestDto {
    /// The folder holding the vault.
    pub folder: LocationDto,
    /// Absent to open with remembered keys.
    pub passphrase: Option<String>,
    /// Keep the unwrapped keys (never the passphrase) in the credential store.
    #[serde(default)]
    pub remember: bool,
    /// On creation: make the vault in a new folder of this name inside `folder`.
    #[serde(default)]
    pub name: Option<String>,
}

/// Asks what a folder is, before offering to unlock or create.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderInspectRequestDto {
    /// Any folder.
    pub folder: LocationDto,
}

/// What a folder is to the vault dialog.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderInspectionDto {
    /// The folder itself or the nearest one above it that holds a vault.
    pub vault_folder: Option<LocationDto>,
    /// Nothing but hidden files, so a vault can be made right here.
    pub empty: bool,
}

/// A vault just made.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderCreatedDto {
    /// The `vault://` location.
    pub location: LocationDto,
    /// Shown once; it is not stored anywhere.
    pub recovery_key: String,
}

/// Sets a new passphrase, proven by the current one or by the recovery key.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderPassphraseRequestDto {
    /// The folder holding the vault.
    pub folder: LocationDto,
    /// The current passphrase.
    pub current: Option<String>,
    /// Or the recovery key, for a forgotten one.
    pub recovery_key: Option<String>,
    /// The new passphrase.
    pub next: String,
}

/// Locks one vault.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderLockRequestDto {
    /// The `vault://` location.
    pub location: LocationDto,
}

/// How long a vault may stay unused before it locks.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedFolderSettingsDto {
    /// Minutes of disuse before a vault locks.
    pub idle_minutes: u32,
}
