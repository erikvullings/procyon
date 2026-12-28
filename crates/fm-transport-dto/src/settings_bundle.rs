//! Exporting, importing and backing up settings (task 0525).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// A part of the settings that moves as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SettingsSectionDto {
    /// Everything not in another section.
    General,
    /// Theme, custom themes and icon theme.
    Themes,
    /// Keyboard shortcuts.
    Keybindings,
    /// The toolbar layout.
    Toolbar,
    /// Favourites, start locations, saved searches and filters.
    Favourites,
    /// Saved connections, without credentials.
    Connections,
    /// Folder synchronisation profiles.
    SyncProfiles,
    /// Multi-rename presets.
    RenamePresets,
    /// File templates.
    Templates,
    /// The assistant's permission rules.
    AgentRules,
    /// MCP servers, without their secrets.
    McpServers,
    /// Semantic vocabularies.
    Vocabularies,
    /// Automation recipes and rules.
    Automation,
}

/// How an imported section meets what is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SettingsImportModeDto {
    /// Add what is new, take the bundle's version of what differs, keep the rest.
    Merge,
    /// Make the section what the bundle has.
    Replace,
}

/// Which sections to export, and where the file goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettingsRequestDto {
    /// The sections to include.
    pub sections: Vec<SettingsSectionDto>,
    /// The folder the bundle is written into.
    pub folder: LocationDto,
}

/// A settings bundle file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBundleRequestDto {
    /// The bundle.
    pub file: LocationDto,
}

/// What importing one section would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSectionPreviewDto {
    /// The section.
    pub section: SettingsSectionDto,
    /// Entries only the bundle has.
    pub added: Vec<String>,
    /// Entries that differ.
    pub changed: Vec<String>,
    /// Entries only this computer has; replacing removes them.
    pub removed: Vec<String>,
}

/// One section to import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsImportChoiceDto {
    /// The section.
    pub section: SettingsSectionDto,
    /// How.
    pub mode: SettingsImportModeDto,
}

/// What to import from a bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportSettingsRequestDto {
    /// The bundle.
    pub file: LocationDto,
    /// The sections to take.
    pub choices: Vec<SettingsImportChoiceDto>,
}

/// One automatic backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBackupDto {
    /// Names it when restoring.
    pub id: String,
    /// When it was made, in seconds since 1970.
    pub created_unix: u64,
}

/// The backup to put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSettingsBackupRequestDto {
    /// From the list of backups.
    pub id: String,
}
