//! Moving settings between computers and back in time (task 0525).

use fm_transport_dto::{
    ExportSettingsRequestDto, ImportSettingsRequestDto, LocationDto, SettingsBackupDto,
    SettingsBundleRequestDto, SettingsSectionPreviewDto,
};

use super::FileManagerService;
use crate::error::ApplicationError;
use crate::settings::bundle_transfer;

impl FileManagerService {
    /// Writes the chosen sections to a new bundle file in `folder`, without any secret.
    ///
    /// # Errors
    /// Nothing is chosen, or the settings or the folder cannot be used.
    pub async fn export_settings(
        &self,
        request: ExportSettingsRequestDto,
    ) -> Result<LocationDto, ApplicationError> {
        bundle_transfer::export(&self.settings_store, &self.providers, request).await
    }

    /// What importing a bundle would add, change and remove. Changes nothing.
    ///
    /// # Errors
    /// The file is not a readable bundle.
    pub async fn preview_settings_import(
        &self,
        request: SettingsBundleRequestDto,
    ) -> Result<Vec<SettingsSectionPreviewDto>, ApplicationError> {
        bundle_transfer::preview(&self.settings_store, &self.providers, request).await
    }

    /// Imports the chosen sections, after backing up what is here.
    ///
    /// # Errors
    /// The file is not a readable bundle or the settings cannot be written.
    pub async fn import_settings(
        &self,
        request: ImportSettingsRequestDto,
    ) -> Result<(), ApplicationError> {
        bundle_transfer::import(&self.settings_store, &self.providers, request).await?;
        self.reload_settings()
    }

    /// The automatic backups, newest first.
    #[must_use]
    pub fn list_settings_backups(&self) -> Vec<SettingsBackupDto> {
        bundle_transfer::backups(&self.settings_store)
    }

    /// Puts a backup back, after backing up what is here.
    ///
    /// # Errors
    /// There is no such backup or it cannot be restored.
    pub fn restore_settings_backup(&self, id: &str) -> Result<(), ApplicationError> {
        bundle_transfer::restore(&self.settings_store, id)?;
        self.reload_settings()
    }

    fn reload_settings(&self) -> Result<(), ApplicationError> {
        let loaded = self.settings_store.load().map_err(|error| {
            tracing::warn!(%error, "imported settings could not be read back");
            ApplicationError::Internal
        })?;
        *self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = loaded.settings;
        Ok(())
    }
}
