//! Moving settings between computers and back in time (task 0525).

use fm_domain::Location;
use fm_settings::{BundleError, ImportMode, Section};
use fm_transport_dto::{
    ExportSettingsRequestDto, ImportSettingsRequestDto, LocationDto, SettingsBackupDto,
    SettingsBundleRequestDto, SettingsImportModeDto, SettingsSectionDto, SettingsSectionPreviewDto,
};
use tokio_util::sync::CancellationToken;

use super::FileManagerService;
use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{entry_of, read_all, write_new};

const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_NAME_SUFFIX: u32 = 99;

const SECTIONS: [(SettingsSectionDto, Section); 13] = [
    (SettingsSectionDto::General, Section::General),
    (SettingsSectionDto::Themes, Section::Themes),
    (SettingsSectionDto::Keybindings, Section::Keybindings),
    (SettingsSectionDto::Toolbar, Section::Toolbar),
    (SettingsSectionDto::Favourites, Section::Favourites),
    (SettingsSectionDto::Connections, Section::Connections),
    (SettingsSectionDto::SyncProfiles, Section::SyncProfiles),
    (SettingsSectionDto::RenamePresets, Section::RenamePresets),
    (SettingsSectionDto::Templates, Section::Templates),
    (SettingsSectionDto::AgentRules, Section::AgentRules),
    (SettingsSectionDto::McpServers, Section::McpServers),
    (SettingsSectionDto::Vocabularies, Section::Vocabularies),
    (SettingsSectionDto::Automation, Section::Automation),
];

fn section(dto: SettingsSectionDto) -> Section {
    SECTIONS
        .iter()
        .find(|(candidate, _)| *candidate == dto)
        .map_or(Section::General, |(_, section)| *section)
}

fn section_dto(section: Section) -> SettingsSectionDto {
    SECTIONS
        .iter()
        .find(|(_, candidate)| *candidate == section)
        .map_or(SettingsSectionDto::General, |(dto, _)| *dto)
}

fn failed(error: BundleError) -> ApplicationError {
    match error {
        BundleError::UnknownBackup => ApplicationError::NotFound,
        BundleError::Invalid(_) | BundleError::Newer | BundleError::Json(_) => {
            ApplicationError::InvalidRequest(error.to_string())
        }
        BundleError::Settings(_) | BundleError::Io(_) => {
            tracing::warn!(%error, "settings bundle failed");
            ApplicationError::Internal
        }
    }
}

impl FileManagerService {
    /// Writes the chosen sections to a new bundle file in `folder`, without any secret.
    ///
    /// # Errors
    /// Nothing is chosen, or the settings or the folder cannot be used.
    pub async fn export_settings(
        &self,
        request: ExportSettingsRequestDto,
    ) -> Result<LocationDto, ApplicationError> {
        if request.sections.is_empty() {
            return Err(ApplicationError::InvalidRequest(
                "choose at least one section".into(),
            ));
        }
        let sections: Vec<Section> = request.sections.into_iter().map(section).collect();
        let bytes =
            fm_settings::export_settings(&self.settings_store, &sections).map_err(failed)?;
        let folder = Location::from(request.folder);
        let provider = self.providers.resolve(&folder)?;
        let date = chrono::Utc::now().format("%Y-%m-%d");
        for suffix in 1..=MAX_NAME_SUFFIX {
            let name = if suffix == 1 {
                format!("procyon-settings-{date}.zip")
            } else {
                format!("procyon-settings-{date}-{suffix}.zip")
            };
            let target = folder
                .join(&name)
                .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
            match write_new(&provider, &target, &bytes, &CancellationToken::new()).await {
                Ok(()) => return Ok(target.into()),
                Err(fm_operations::ExecutionError::Provider(fm_vfs::VfsError::AlreadyExists {
                    ..
                })) => {}
                Err(fm_operations::ExecutionError::Provider(error)) => return Err(error.into()),
                Err(_) => return Err(ApplicationError::Internal),
            }
        }
        Err(ApplicationError::InvalidRequest(
            "too many exports already exist in this folder".into(),
        ))
    }

    async fn bundle_bytes(&self, file: LocationDto) -> Result<Vec<u8>, ApplicationError> {
        let file = Location::from(file);
        let provider = self.providers.resolve(&file)?;
        let entry = entry_of(&file);
        let size = provider.file_size(&entry, CancellationToken::new()).await?;
        if size > MAX_BUNDLE_BYTES {
            return Err(ApplicationError::InvalidRequest(
                "the file is too large to be a settings bundle".into(),
            ));
        }
        read_all(&provider, &entry, &CancellationToken::new())
            .await
            .map_err(|_| ApplicationError::Internal)
    }

    /// What importing a bundle would add, change and remove. Changes nothing.
    ///
    /// # Errors
    /// The file is not a readable bundle.
    pub async fn preview_settings_import(
        &self,
        request: SettingsBundleRequestDto,
    ) -> Result<Vec<SettingsSectionPreviewDto>, ApplicationError> {
        let bytes = self.bundle_bytes(request.file).await?;
        let previews = fm_settings::preview_import(&self.settings_store, &bytes).map_err(failed)?;
        Ok(previews
            .into_iter()
            .map(|preview| SettingsSectionPreviewDto {
                section: section_dto(preview.section),
                added: preview.added,
                changed: preview.changed,
                removed: preview.removed,
            })
            .collect())
    }

    /// Imports the chosen sections, after backing up what is here.
    ///
    /// # Errors
    /// The file is not a readable bundle or the settings cannot be written.
    pub async fn import_settings(
        &self,
        request: ImportSettingsRequestDto,
    ) -> Result<(), ApplicationError> {
        let bytes = self.bundle_bytes(request.file).await?;
        let choices: Vec<(Section, ImportMode)> = request
            .choices
            .into_iter()
            .map(|choice| {
                let mode = match choice.mode {
                    SettingsImportModeDto::Merge => ImportMode::Merge,
                    SettingsImportModeDto::Replace => ImportMode::Replace,
                };
                (section(choice.section), mode)
            })
            .collect();
        fm_settings::import_settings(&self.settings_store, &bytes, &choices).map_err(failed)?;
        self.reload_settings()
    }

    /// The automatic backups, newest first.
    #[must_use]
    pub fn list_settings_backups(&self) -> Vec<SettingsBackupDto> {
        fm_settings::list_backups(self.settings_store.directory())
            .into_iter()
            .map(|backup| SettingsBackupDto {
                id: backup.id,
                created_unix: backup.created_unix,
            })
            .collect()
    }

    /// Puts a backup back, after backing up what is here.
    ///
    /// # Errors
    /// There is no such backup or it cannot be restored.
    pub fn restore_settings_backup(&self, id: &str) -> Result<(), ApplicationError> {
        fm_settings::restore_backup(self.settings_store.directory(), id).map_err(failed)?;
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
