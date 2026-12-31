//! Request validation, provider resolution and executor construction.
//!
//! Locks: reads the shared `settings` mutex briefly while planning; creates the per-request
//! `space_note` shared by every copy executor of one request (task 0272).

use crate::rejection::{Rejection, reason};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use fm_domain::Location;
use fm_operations::{OperationExecutor, UndoAction, UndoPlan};
use fm_platform::{PlatformAdapter, PlatformCapabilities};
use fm_settings::Settings;
use fm_transport_dto::{OperationKindDto, StartOperationRequestDto, SymlinkPolicyDto};
use fm_vfs::{ProviderCapabilities, ProviderRegistry};

use super::archive::{ArchiveCreationFormat, CreateArchiveExecutor};
use super::copy::CopyExecutor;
use super::create_rename::{
    CreateDirectoryExecutor, CreateFileExecutor, RenameExecutor, RenameGroupExecutor,
};
use super::delete::{DeleteExecutor, TrashExecutor};
use super::download::{DownloadFileExecutor, download_url};
use super::group::{CopyGroupExecutor, DuplicateExecutor, MoveGroupExecutor};
use super::moves::{FilingGuard, MoveExecutor};
use super::transfer_plan::TransferPlan;
use super::undo::{GroupUndoExecutor, GuardedUndoExecutor, UndoExecutor};
use crate::error::ApplicationError;

#[derive(Clone)]
pub(crate) struct OperationPlanner {
    pub(super) providers: ProviderRegistry,
    pub(super) platform: Arc<dyn PlatformAdapter>,
    pub(super) settings: Arc<Mutex<Settings>>,
    pub(super) audit_log_path: PathBuf,
    pub(super) force_cross_volume_moves: Arc<AtomicBool>,
    /// Whether downloads may read this machine and its network.
    local_downloads: bool,
    /// Where operations announce effects other capabilities follow (task 0428 write-back).
    pub(super) file_changes: Arc<crate::operations::file_changes::FileChangeHub>,
}

impl OperationPlanner {
    pub(crate) fn new(
        providers: ProviderRegistry,
        platform: Arc<dyn PlatformAdapter>,
        settings: Arc<Mutex<Settings>>,
        audit_log_path: PathBuf,
        force_cross_volume_moves: Arc<AtomicBool>,
    ) -> Self {
        Self {
            providers,
            platform,
            settings,
            audit_log_path,
            force_cross_volume_moves,
            local_downloads: false,
            file_changes: Arc::default(),
        }
    }

    /// Lets executors announce what they changed to the capabilities that follow files.
    #[must_use]
    pub(crate) fn with_file_changes(
        mut self,
        file_changes: Arc<crate::operations::file_changes::FileChangeHub>,
    ) -> Self {
        self.file_changes = file_changes;
        self
    }

    /// For a host running on the person's own machine: a dropped link may point into their
    /// network. A server host never allows that.
    #[must_use]
    pub(crate) fn with_local_downloads(mut self, local_downloads: bool) -> Self {
        self.local_downloads = local_downloads;
        self
    }

    pub(crate) fn providers(&self) -> &ProviderRegistry {
        &self.providers
    }

    /// Whether a photo's sidecars follow it (the "Keep sidecars with their photos" setting).
    pub(crate) fn keeps_sidecars(&self) -> bool {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keep_sidecars_with_photos
    }

    pub(crate) fn plan(
        &self,
        kind: OperationKindDto,
        request: &StartOperationRequestDto,
    ) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
        self.plan_with_resume(kind, request, Arc::new(HashMap::new()), None)
    }

    /// Plans like [`Self::plan`], but lets copies continue from interrupted private partials
    /// (task 0303): `resume_hints` maps a source file to the partial a previous run left for it.
    /// Each hint is proven again at execution time and discarded when it does not hold.
    pub(crate) fn plan_with_resume(
        &self,
        kind: OperationKindDto,
        request: &StartOperationRequestDto,
        resume_hints: Arc<HashMap<Location, Location>>,
        filing: Option<FilingGuard>,
    ) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
        let destination = request.destination.clone().map(Into::into);
        // Shared by every copy executor of this request: where the "space check skipped"
        // warning waits for the first completed item (task 0272).
        let space_note: Arc<Mutex<Option<(u64, u64)>>> = Arc::new(Mutex::new(None));
        Ok(match kind {
            OperationKindDto::CreateArchive | OperationKindDto::MoveToArchive => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "createArchive requires at least one source".into(),
                    ));
                }
                let destination: Location = destination.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest(
                        "createArchive requires an archive destination".into(),
                    )
                })?;
                let destination_name = destination
                    .name()
                    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
                let format = ArchiveCreationFormat::from_request(
                    Path::new(&destination_name),
                    request.archive_format,
                )?;
                let options = format.options(
                    request.archive_compression_level,
                    request.archive_options.as_ref(),
                )?;
                let sources = request
                    .sources
                    .iter()
                    .map(|source| Location::from(source.clone()))
                    .collect::<Vec<_>>();
                // Every location must be served by a registered provider; a local destination or
                // source must also be a real path, and a remote destination must be writable.
                for source in &sources {
                    self.providers.resolve(source)?;
                }
                let destination_provider = self.providers.resolve(&destination)?;
                if destination.provider_id.as_str() != "local" {
                    destination_provider
                        .capabilities_for(&destination)?
                        .require(ProviderCapabilities::WRITE)?;
                }
                Arc::new(CreateArchiveExecutor {
                    providers: self.providers.clone(),
                    destination,
                    sources,
                    options,
                    remove_sources: kind == OperationKindDto::MoveToArchive,
                })
            }
            OperationKindDto::CreateDirectory => {
                let parent = destination.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest(
                        "createDirectory requires a destination directory".into(),
                    )
                })?;
                let name = request.name.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest("createDirectory requires a name".into())
                })?;
                let provider = self
                    .providers
                    .resolve(&parent)
                    .map_err(ApplicationError::from)?;
                provider
                    .capabilities_for(&parent)
                    .map_err(ApplicationError::from)?
                    .require(ProviderCapabilities::CREATE_DIRECTORY)
                    .map_err(ApplicationError::from)?;
                Arc::new(CreateDirectoryExecutor {
                    organizer: matches!(filing, Some(FilingGuard::CreateDirectory)),
                    provider,
                    parent,
                    name,
                    create_intermediates: request.create_intermediate_directories,
                })
            }
            OperationKindDto::CreateFile => {
                let parent = destination.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest(
                        "createFile requires a destination directory".into(),
                    )
                })?;
                let name = request.name.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest("createFile requires a name".into())
                })?;
                let provider = self
                    .providers
                    .resolve(&parent)
                    .map_err(ApplicationError::from)?;
                // Reuses the WRITE capability rather than a dedicated CREATE_FILE bit: creating an
                // empty file is just opening a writer and immediately shutting it down with no
                // bytes written, so every provider that can write a file can already do this.
                provider
                    .capabilities_for(&parent)
                    .map_err(ApplicationError::from)?
                    .require(ProviderCapabilities::WRITE)
                    .map_err(ApplicationError::from)?;
                match &request.source_url {
                    Some(url) => Arc::new(DownloadFileExecutor {
                        provider,
                        parent,
                        name,
                        url: download_url(url)?,
                        local_network: self.local_downloads,
                    }) as Arc<dyn OperationExecutor>,
                    None => Arc::new(CreateFileExecutor {
                        provider,
                        parent,
                        name,
                        content: request
                            .initial_content
                            .clone()
                            .unwrap_or_default()
                            .into_bytes(),
                    }),
                }
            }
            OperationKindDto::GitCommit => {
                crate::files::git_files::plan_git_commit(&self.providers, request)?
            }
            OperationKindDto::GitPull => crate::files::git_sync::plan_git_sync(
                &self.providers,
                request,
                crate::files::git_sync::GitSyncKind::Pull,
            )?,
            OperationKindDto::GitPush => crate::files::git_sync::plan_git_sync(
                &self.providers,
                request,
                crate::files::git_sync::GitSyncKind::Push,
            )?,
            OperationKindDto::TransformImages => {
                crate::media::image_batch::plan_transform_images(&self.providers, request)?
            }
            OperationKindDto::EditAudioTags => {
                crate::media::audio_tags::plan_edit_audio_tags(&self.providers, request)?
            }
            OperationKindDto::CompressComics => {
                crate::media::comic_compression::plan_compress_comics(&self.providers, request)?
            }
            OperationKindDto::EditPdf => {
                crate::media::pdf_edit::plan_edit_pdf(&self.providers, request)?
            }
            OperationKindDto::TransformGeo => {
                crate::media::geo_transform::plan_transform_geo(&self.providers, request)?
            }
            OperationKindDto::ChangeAttributes => {
                crate::operations::attribute_change::plan_change_attributes(
                    &self.providers,
                    request,
                )?
            }
            OperationKindDto::SplitFile => {
                crate::files::split_combine::plan_split_file(&self.providers, request)?
            }
            OperationKindDto::CombineFiles => {
                crate::files::split_combine::plan_combine_files(&self.providers, request)?
            }
            OperationKindDto::EditImageMetadata => {
                crate::media::image_metadata_edit::plan_edit_image_metadata(
                    &self.providers,
                    request,
                )?
            }
            OperationKindDto::CullPhotos => crate::photos::culling_executor::plan_culling(
                &self.providers,
                &self.file_changes,
                request,
            )?,
            OperationKindDto::WriteBackPhotoAnnotations => {
                crate::photos::write_back_executor::plan_write_back(
                    &self.providers,
                    &self.file_changes,
                    request,
                )?
            }
            OperationKindDto::CreateLink => crate::files::link_operation::plan_create_link(
                &self.providers,
                &self.platform,
                request,
            )?,
            OperationKindDto::Rename if request.destinations.is_empty() => {
                if request.sources.len() != 1 {
                    return Err(ApplicationError::InvalidRequest(
                        "rename requires exactly one source, or a destinations entry per source"
                            .into(),
                    ));
                }
                let destination = destination.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest("rename requires a destination".into())
                })?;
                let source: Location = request.sources[0].clone().into();
                let provider = self
                    .providers
                    .resolve(&source)
                    .map_err(ApplicationError::from)?;
                if source.provider_id != destination.provider_id {
                    return Err(ApplicationError::from(Rejection::new(
                        reason::RENAME_ACROSS_PROVIDERS,
                        "rename cannot cross providers",
                    )));
                }
                provider
                    .capabilities_for(&source)
                    .map_err(ApplicationError::from)?
                    .require(ProviderCapabilities::RENAME)
                    .map_err(ApplicationError::from)?;
                Arc::new(RenameExecutor {
                    provider,
                    source,
                    destination,
                    source_fingerprint: Mutex::new(None),
                    destination_fingerprint: Mutex::new(None),
                })
            }
            OperationKindDto::Rename => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "rename requires at least one source".into(),
                    ));
                }
                if request.destinations.len() != request.sources.len() {
                    return Err(ApplicationError::InvalidRequest(
                        "rename destinations must include exactly one entry per source".into(),
                    ));
                }
                let mut renames = Vec::with_capacity(request.sources.len());
                for (source_dto, destination_dto) in
                    request.sources.iter().zip(request.destinations.iter())
                {
                    let source: Location = source_dto.clone().into();
                    let destination: Location = destination_dto.clone().into();
                    let provider = self
                        .providers
                        .resolve(&source)
                        .map_err(ApplicationError::from)?;
                    if source.provider_id != destination.provider_id {
                        return Err(ApplicationError::from(Rejection::new(
                            reason::RENAME_ACROSS_PROVIDERS,
                            "rename cannot cross providers",
                        )));
                    }
                    provider
                        .capabilities_for(&source)
                        .map_err(ApplicationError::from)?
                        .require(ProviderCapabilities::RENAME)
                        .map_err(ApplicationError::from)?;
                    renames.push(RenameExecutor {
                        provider,
                        source,
                        destination,
                        source_fingerprint: Mutex::new(None),
                        destination_fingerprint: Mutex::new(None),
                    });
                }
                Arc::new(RenameGroupExecutor::new(renames, request.allow_partial))
            }
            OperationKindDto::Copy => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "copy requires at least one source".into(),
                    ));
                }
                let destination_directory = destination.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest("copy requires a destination directory".into())
                })?;
                let destination_provider = self
                    .providers
                    .resolve(&destination_directory)
                    .map_err(ApplicationError::from)?;
                destination_provider
                    .capabilities_for(&destination_directory)
                    .map_err(ApplicationError::from)?
                    .require(ProviderCapabilities::WRITE)
                    .map_err(ApplicationError::from)?;
                let mut copies = Vec::new();
                let archive_reader = Arc::new(fm_archive::OperationTarReader::default());
                for source_dto in &request.sources {
                    let source: Location = source_dto.clone().into();
                    let source_provider = self
                        .providers
                        .resolve(&source)
                        .map_err(ApplicationError::from)?;
                    source_provider
                        .capabilities_for(&source)
                        .map_err(ApplicationError::from)?
                        .require(ProviderCapabilities::READ)
                        .map_err(ApplicationError::from)?;
                    let transfer = TransferPlan::resolve(
                        &source_provider,
                        &source,
                        &destination_provider,
                        &destination_directory,
                    )?;
                    copies.push(CopyExecutor {
                        archive_reader: Some(Arc::clone(&archive_reader)),
                        source_provider,
                        destination_provider: Arc::clone(&destination_provider),
                        destination_directory: destination_directory.clone(),
                        temporary: Mutex::default(),
                        planned: Mutex::new(HashMap::new()),
                        directories: Mutex::new(Vec::new()),
                        symlink_policy: request.symlink_policy,
                        root_name: Mutex::new(None),
                        source_override: Some(source),
                        continue_on_error: true,
                        completed_root_destination: Mutex::new(None),
                        created_destinations: Mutex::new(Vec::new()),
                        replaced_existing: AtomicBool::new(false),
                        claimed: Default::default(),
                        copied_from: Default::default(),
                        resumed_destinations: Mutex::new(Vec::new()),
                        renamed_existing: Mutex::new(Vec::new()),
                        durable: false,
                        aliases: Default::default(),
                        transfer,
                        check_capacity: false,
                        skip_space_check: request.skip_space_check,
                        space_note: Arc::clone(&space_note),
                        resume_hints: Arc::clone(&resume_hints),
                    });
                }
                Arc::new(CopyGroupExecutor {
                    copies,
                    stale_sources: Mutex::new(HashMap::new()),
                })
            }
            OperationKindDto::Move => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "move requires at least one source".into(),
                    ));
                }
                let destination_directory = destination.clone().ok_or_else(|| {
                    ApplicationError::InvalidRequest("move requires a destination directory".into())
                })?;
                let destination_provider = self
                    .providers
                    .resolve(&destination_directory)
                    .map_err(ApplicationError::from)?;
                let mut moves = Vec::new();
                for source_dto in &request.sources {
                    let source: Location = source_dto.clone().into();
                    let source_provider = self
                        .providers
                        .resolve(&source)
                        .map_err(ApplicationError::from)?;
                    let transfer = TransferPlan::resolve(
                        &source_provider,
                        &source,
                        &destination_provider,
                        &destination_directory,
                    )?;
                    let copy = CopyExecutor {
                        archive_reader: None,
                        source_provider: Arc::clone(&source_provider),
                        destination_provider: Arc::clone(&destination_provider),
                        destination_directory: destination_directory.clone(),
                        temporary: Mutex::default(),
                        planned: Mutex::new(HashMap::new()),
                        directories: Mutex::new(Vec::new()),
                        symlink_policy: request.symlink_policy,
                        root_name: Mutex::new(None),
                        source_override: Some(source.clone()),
                        continue_on_error: false,
                        completed_root_destination: Mutex::new(None),
                        created_destinations: Mutex::new(Vec::new()),
                        replaced_existing: AtomicBool::new(false),
                        claimed: Default::default(),
                        copied_from: Default::default(),
                        resumed_destinations: Mutex::new(Vec::new()),
                        renamed_existing: Mutex::new(Vec::new()),
                        durable: true,
                        aliases: Default::default(),
                        transfer,
                        check_capacity: false,
                        skip_space_check: request.skip_space_check,
                        space_note: Arc::clone(&space_note),
                        resume_hints: Arc::clone(&resume_hints),
                    };
                    moves.push(MoveExecutor {
                        filing: filing.clone(),
                        source,
                        source_provider,
                        destination_provider: Arc::clone(&destination_provider),
                        destination_directory: destination_directory.clone(),
                        copy,
                        fallback: Mutex::new(false),
                        force_fallback: self.force_cross_volume_moves.load(Ordering::Relaxed),
                        transfer,
                        source_fingerprint: Mutex::new(None),
                        destination_fingerprint: Mutex::new(None),
                        published_directories: Mutex::new(Vec::new()),
                        left_behind: AtomicBool::new(false),
                    });
                }
                Arc::new(MoveGroupExecutor {
                    moves,
                    stale_sources: Mutex::new(HashMap::new()),
                })
            }
            OperationKindDto::Duplicate => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "duplicate requires at least one source".into(),
                    ));
                }
                let mut copies = Vec::new();
                for source_dto in &request.sources {
                    let source: Location = source_dto.clone().into();
                    let parent = source
                        .parent()
                        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
                        .ok_or_else(|| {
                            ApplicationError::from(Rejection::new(
                                reason::CANNOT_DUPLICATE_ROOT,
                                "cannot duplicate a filesystem root",
                            ))
                        })?;
                    let provider = self
                        .providers
                        .resolve(&source)
                        .map_err(ApplicationError::from)?;
                    let transfer = TransferPlan::resolve(&provider, &source, &provider, &parent)?;
                    copies.push(CopyExecutor {
                        archive_reader: None,
                        source_provider: Arc::clone(&provider),
                        destination_provider: provider,
                        destination_directory: parent,
                        temporary: Mutex::default(),
                        planned: Mutex::new(HashMap::new()),
                        directories: Mutex::new(Vec::new()),
                        symlink_policy: request.symlink_policy,
                        root_name: Mutex::new(None),
                        source_override: Some(source),
                        continue_on_error: true,
                        completed_root_destination: Mutex::new(None),
                        created_destinations: Mutex::new(Vec::new()),
                        replaced_existing: AtomicBool::new(false),
                        claimed: Default::default(),
                        copied_from: Default::default(),
                        resumed_destinations: Mutex::new(Vec::new()),
                        renamed_existing: Mutex::new(Vec::new()),
                        durable: false,
                        aliases: Default::default(),
                        transfer,
                        check_capacity: true,
                        skip_space_check: request.skip_space_check,
                        space_note: Arc::clone(&space_note),
                        resume_hints: Arc::clone(&resume_hints),
                    });
                }
                Arc::new(DuplicateExecutor { copies })
            }
            OperationKindDto::Delete => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "delete requires at least one source".into(),
                    ));
                }
                let requires_confirmation = self
                    .settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .confirm_permanent_delete;
                let mut providers = HashMap::new();
                for source in &request.sources {
                    let location: Location = source.clone().into();
                    let provider = self
                        .providers
                        .resolve(&location)
                        .map_err(ApplicationError::from)?;
                    provider
                        .capabilities_for(&location)
                        .map_err(ApplicationError::from)?
                        .require(ProviderCapabilities::DELETE)
                        .map_err(ApplicationError::from)?;
                    providers.insert(location.provider_id.clone(), provider);
                }
                Arc::new(DeleteExecutor {
                    providers,
                    override_read_only: request.override_read_only,
                    audit_log_path: self.audit_log_path.clone(),
                    deleted: AtomicU64::new(0),
                    audited: AtomicBool::new(false),
                    requires_confirmation: requires_confirmation
                        && !request.permanent_delete_confirmed,
                })
            }
            OperationKindDto::Trash => {
                if request.sources.is_empty() {
                    return Err(ApplicationError::InvalidRequest(
                        "trash requires at least one source".into(),
                    ));
                }
                if !self
                    .platform
                    .capabilities()
                    .contains(PlatformCapabilities::TRASH)
                {
                    return Err(crate::settings::platform_mapping::platform_failure(
                        fm_platform::PlatformError::Unsupported {
                            capability: PlatformCapabilities::TRASH,
                        },
                    ));
                }
                Arc::new(TrashExecutor {
                    platform: Arc::clone(&self.platform),
                    providers: self.providers.clone(),
                    restored_entries: Mutex::new(Vec::new()),
                })
            }
            OperationKindDto::Undo => {
                return Err(ApplicationError::InvalidRequest(
                    "undo must target a completed operation through the undo endpoint".into(),
                ));
            }
            OperationKindDto::Search => {
                return Err(ApplicationError::InvalidRequest(
                    "search is handled via start_search, not the operation executor".into(),
                ));
            }
            OperationKindDto::LanSend | OperationKindDto::LanReceive => {
                return Err(ApplicationError::InvalidRequest(
                    "transfers between computers are started with their own actions".into(),
                ));
            }
            OperationKindDto::Compare => {
                return Err(ApplicationError::InvalidRequest(
                    "compare is handled via start_comparison, not the operation executor".into(),
                ));
            }
        })
    }

    pub(crate) fn plan_undo(
        &self,
        plan: UndoPlan,
    ) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
        if plan.actions.is_empty() {
            return Err(ApplicationError::from(Rejection::new(
                fm_operations::codes::undo::NO_EFFECTS,
                "This operation has no effects to undo.",
            )));
        }
        if let Some(group) = GroupUndoExecutor::for_plan(&self.providers, &self.platform, &plan) {
            return Ok(Arc::new(group));
        }
        let guard = UndoExecutor {
            providers: self.providers.clone(),
            platform: Arc::clone(&self.platform),
            plan: plan.clone(),
        };
        let cross_provider = plan.actions.iter().find_map(|action| match action {
            UndoAction::CrossProviderMoveBack {
                original,
                current_root,
                ..
            } => Some((original, current_root)),
            _ => None,
        });
        if let Some((original, current_root)) = cross_provider {
            if plan.actions.len() != 1 {
                return Err(ApplicationError::from(Rejection::new(
                    reason::CROSS_PROVIDER_UNDO_COMBINED,
                    "Cross-provider undo cannot be combined with other inverse actions.",
                )));
            }
            let destination = original
                .parent()
                .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
                .ok_or_else(|| {
                    ApplicationError::from(Rejection::new(
                        reason::PROVIDER_ROOT_NOT_RESTORABLE,
                        "A provider root cannot be restored by move undo.",
                    ))
                })?;
            let request = StartOperationRequestDto {
                operation_type: OperationKindDto::Move,
                sources: vec![current_root.entry.location.clone().into()],
                destination: Some(destination.into()),
                destinations: Vec::new(),
                conflict_policy: fm_transport_dto::OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                source_url: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                photo_culling: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                image_transform: None,
                pdf_edit: None,
                audio_tag_edit: None,
                comic_compression: None,
                git_commit: None,
                symlink_policy: SymlinkPolicyDto::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                keep_windows_metadata: None,
                allow_partial: false,
            };
            let inner = self.plan(OperationKindDto::Move, &request)?;
            return Ok(Arc::new(GuardedUndoExecutor { guard, inner }));
        }
        Ok(Arc::new(guard))
    }
}
