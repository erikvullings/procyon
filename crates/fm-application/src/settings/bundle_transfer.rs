//! Settings bundles read from and written to any location, and their DTOs (task 0525).

use fm_domain::Location;
use fm_settings::{BundleError, ImportMode, Section};
use fm_transport_dto::{
    ExportSettingsRequestDto, ImportSettingsRequestDto, LocationDto, SettingsBackupDto,
    SettingsBundleRequestDto, SettingsImportModeDto, SettingsSectionDto, SettingsSectionPreviewDto,
};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{entry_of, read_all, write_new};
use fm_settings::SettingsStore;
use fm_vfs::ProviderRegistry;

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

/// Writes the chosen sections to a new bundle file in the folder, without any secret.
pub(crate) async fn export(
    store: &SettingsStore,
    providers: &ProviderRegistry,
    request: ExportSettingsRequestDto,
) -> Result<LocationDto, ApplicationError> {
    if request.sections.is_empty() {
        return Err(ApplicationError::InvalidRequest(
            "choose at least one section".into(),
        ));
    }
    let sections: Vec<Section> = request.sections.into_iter().map(section).collect();
    let bytes = fm_settings::export_settings(store, &sections).map_err(failed)?;
    let folder = Location::from(request.folder);
    let provider = providers.resolve(&folder)?;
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

async fn read(
    providers: &ProviderRegistry,
    file: LocationDto,
) -> Result<Vec<u8>, ApplicationError> {
    let file = Location::from(file);
    let provider = providers.resolve(&file)?;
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

/// What importing a bundle would add, change and remove.
pub(crate) async fn preview(
    store: &SettingsStore,
    providers: &ProviderRegistry,
    request: SettingsBundleRequestDto,
) -> Result<Vec<SettingsSectionPreviewDto>, ApplicationError> {
    let bytes = read(providers, request.file).await?;
    let previews = fm_settings::preview_import(store, &bytes).map_err(failed)?;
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
pub(crate) async fn import(
    store: &SettingsStore,
    providers: &ProviderRegistry,
    request: ImportSettingsRequestDto,
) -> Result<(), ApplicationError> {
    let bytes = read(providers, request.file).await?;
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
    fm_settings::import_settings(store, &bytes, &choices).map_err(failed)
}

/// The automatic backups, newest first.
pub(crate) fn backups(store: &SettingsStore) -> Vec<SettingsBackupDto> {
    fm_settings::list_backups(store.directory())
        .into_iter()
        .map(|backup| SettingsBackupDto {
            id: backup.id,
            created_unix: backup.created_unix,
        })
        .collect()
}

/// Puts a backup back, after backing up what is here.
pub(crate) fn restore(store: &SettingsStore, id: &str) -> Result<(), ApplicationError> {
    fm_settings::restore_backup(store.directory(), id).map_err(failed)
}
