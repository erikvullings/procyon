//! Tauri commands: thin wrappers over `FileManagerService`, mirroring the
//! semantic REST API rather than reproducing HTTP concepts (spec §11).
//!
use crate::command_failure::CommandFailure;
use crate::command_table::service_command;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Manager, Runtime, State, Window};
use uuid::Uuid;

use fm_application::semantic_component_mapping::semantic_component_error_to_dto;
use fm_application::semantic_library_mapping::semantic_library_error_to_dto;
use fm_application::semantic_ocr::OcrRemediationJobId;
use fm_application::semantic_ocr_mapping::{
    remediation_scope_from_dto, semantic_ocr_error_to_dto, semantic_ocr_job_to_dto,
    semantic_ocr_status_to_dto,
};
use fm_domain::OperationId;
use fm_transport_dto::{
    AcceptSemanticInstallationOfferRequestDto, AcceptSshHostKeyRequestDto, ActionDescriptorDto,
    ActionResultDto, AnswerSshPromptRequestDto, ApplicationErrorDto, ApplySyncPlanRequestDto,
    ApplySyncPlanResponseDto, ArchiveCredentialRequestDto, ArchiveEditDto,
    ArchiveSummaryRequestDto, ArchiveSummaryResponseDto, AttachSemanticVocabularyRequestDto,
    BeginOneDriveAuthorizationResponseDto, CalculateFolderSizeRequestDto,
    CalculateFolderSizeResponseDto, CancelSemanticOcrRemediationRequestDto,
    CheckpointSemanticModelMigrationRequestDto, ChecksumFileDto, ChecksumPageDto,
    CompareDiskUsageScanRequestDto, CompareDiskUsageScanResponseDto, ComparisonPageDto,
    CompleteSemanticModelMigrationRequestDto, ConfirmSemanticEnrolmentRequestDto,
    ConfirmSemanticExclusionRequestDto, ConfirmSemanticIndexRemovalRequestDto,
    ConfirmSemanticModelMigrationRequestDto, ConnectionDto, ConnectionStateDto,
    CreateConnectionRequestDto, CreateSemanticIndexRemovalPlanRequestDto,
    CreateSemanticInstallationOfferRequestDto, CreateShareLinkRequestDto,
    CreateWorkspaceRequestDto, DeleteLlmProfileRequestDto, DeleteSavedDiskUsageScanRequestDto,
    DeleteSemanticVocabularyImpactDto, DeleteSemanticVocabularyRequestDto, DescribeVideoRequestDto,
    DiagnosticErrorDto, DiagnosticsDto, DirectorySnapshotDto,
    DiscoverApplicationUninstallCandidatesRequestDto,
    DiscoverApplicationUninstallCandidatesResponseDto, DocumentSummaryDto,
    DocumentSummaryPreviewDto, DocxPreviewSessionRequestDto, DuplicatePageDto, EntryMetadataDto,
    EntryMetadataRequest, EntrySummaryDto, ExportSemanticVocabularyResponseDto, FinderTagsDto,
    GenerateDocumentSummaryRequestDto, GenerateSyncPlanRequestDto, GetDocumentSummaryRequestDto,
    GetFileGitHistoryRequestDto, GetFileGitHistoryResponseDto, GetGitRepositoryRequestDto,
    GetGitRepositoryResponseDto, GetSemanticFolderStatusRequestDto, HostKeyProbeDto,
    ImportSemanticLocalModelRequestDto, ImportSemanticVocabularyRequestDto,
    ImportSshConfigRequestDto, InspectSemanticJsonlRequestDto,
    InstallSemanticWorkerPatchRequestDto, InvokeActionRequestDto, LinkOptionsDto,
    LinkOptionsRequestDto, ListDirectoryChildrenRequest, ListDirectoryRequest,
    ListSavedDiskUsageScansRequestDto, ListSavedDiskUsageScansResponseDto, LlmEndpointLocalityDto,
    LlmModelLimitsDto, LlmProfileDto, LlmProfileExportDto, LlmProfilePresetDto,
    LlmProfileTestResultDto, LlmRoleDto, LlmRolesDto, LocationDto, MoveSemanticDataRequestDto,
    NavigateRequest, OneDriveAuthorizationAttemptDto, OneDriveDriveOptionsDto,
    OpenDocxPreviewRequestDto, OpenDocxPreviewResponseDto, OpenPptxPreviewRequestDto,
    OpenPptxPreviewResponseDto, OpenStructuredViewRequestDto, OpenStructuredViewResponseDto,
    OperationDto, OperationQueueStatusDto, PlanSemanticExclusionRequestDto,
    PlanSemanticModelMigrationRequestDto, PluginDescriptorDto, PluginLogEntryDto, PluginStatusDto,
    PptxPreviewSessionRequestDto, PreviewDocumentSummaryRequestDto,
    PreviewSemanticEnrolmentRequestDto, PreviousVersionTargetDto, PreviousVersionsRequestDto,
    PreviousVersionsResponseDto, ProposeThemeConceptRequestDto, ProposedConceptDto,
    ReadDocxPreviewResourceRequestDto, ReadDocxPreviewResourceResponseDto, ReadFileRangeRequestDto,
    ReadFileRangeResponseDto, ReadPptxPreviewPdfRequestDto, ReadStructuredJsonWindowRequestDto,
    ReadStructuredJsonWindowResponseDto, ReadStructuredRowsRequestDto,
    ReadStructuredRowsResponseDto, ReadVideoSubtitleRequestDto,
    RemoveApplicationDockIconRequestDto, RemoveApplicationDockIconResponseDto,
    RenderChecksumFileRequestDto, ResolveArchiveEditRequestDto, ResolveOperationConflictRequestDto,
    ResumeSemanticCleanupRequestDto, ReviewConceptCandidateRequestDto, RuntimeCapabilitiesDto,
    SaveChecksumFileRequestDto, SaveChecksumFileResponseDto, SaveDiskUsageScanRequestDto,
    SaveLlmProfileRequestDto, SaveLlmRoleRequestDto, SavedDiskUsageScanDto, SavedVersionCopyDto,
    ScanDiskUsageRequestDto, SearchInFileRequestDto, SearchInFileResponseDto,
    SearchStructuredRowsRequestDto, SearchStructuredRowsResponseDto,
    SemanticComponentCapabilitiesDto, SemanticComponentErrorDto, SemanticComponentStatusDto,
    SemanticDataMoveReceiptDto, SemanticEnrolmentPreviewDto, SemanticExclusionPlanDto,
    SemanticFolderStatusDto, SemanticIndexRemovalPlanDto, SemanticIndexRemovalReceiptDto,
    SemanticInstallReceiptDto, SemanticInstallationOfferDto, SemanticJsonlInspectionDto,
    SemanticLibraryCapabilitiesDto, SemanticLibraryErrorDto, SemanticLibraryRevisionRequestDto,
    SemanticLibraryStatusDto, SemanticModelMigrationPlanDto, SemanticModelMigrationProgressDto,
    SemanticModelProfileDto, SemanticModelSelectionDto, SemanticOcrErrorDto, SemanticOcrJobDto,
    SemanticOcrStatusDto, SemanticUninstallReceiptDto, SemanticVocabularyDto,
    SemanticWorkerPatchResponseDto, SetDirectoryWatchesRequest, SetPaneActivityRequest,
    SetSemanticOcrConsentRequestDto, SetSemanticOcrReplaceOriginalRequestDto, SettingsDto,
    ShareLinkDto, SkosDocumentDto, SpotlightCommentDto, SshConfigImportResultDto,
    SshConfigPreviewDto, StartChecksumRequestDto, StartChecksumResponseDto,
    StartComparisonRequestDto, StartComparisonResponseDto, StartDuplicateScanRequestDto,
    StartDuplicateScanResponseDto, StartOperationRequestDto, StartSearchRequestDto,
    StartSearchResponseDto, StartSemanticOcrRemediationRequestDto, StructuredViewSessionRequestDto,
    StructuredViewStatusDto, SwitchGitBranchRequestDto, SwitchGitBranchResponseDto, SyncPlanDto,
    ThemeGapsDto, ThemeGapsRequestDto, UninstallSemanticComponentsRequestDto,
    UpdateConnectionRequestDto, UpdateGemmaMediaRequestDto,
    UpdateSemanticEligibilityOverridesRequestDto, UpdateSemanticRootWorkspacesRequestDto,
    UpdateSemanticVocabularyLabellingRequestDto, UpdateStructuredViewRequestDto,
    ValidateRenameBatchRequestDto, ValidateRenameBatchResponseDto, VerificationReportDto,
    VerifyChecksumFileRequestDto, VideoDescriptionDto, VideoSubtitleDocumentDto,
    VocabularyIdRequestDto, WorkspaceCommandDto, WorkspaceDto, WorkspaceSummaryDto,
};

#[cfg(target_os = "windows")]
use std::any::Any;

use fm_terminal::{OpenTerminal, TerminalError, TerminalEvent, TerminalRegistry, TerminalSize};

use crate::{
    AppState, event_stream::EventSubscriptionRegistry, native_menu::NativeMenuActionChannel,
};

const RELOAD_WEBVIEW_MENU_ID: &str = "ui.reloadWebview";

/// Opens (or reuses) an embedded terminal session for `location` - a local
/// PTY for a `file:` location, or a remote PTY over SSH (task 0105) for a
/// `sftp:` one. A local location whose native path cannot be resolved falls
/// through to [`TerminalRegistry::open`]'s own `UnsupportedLocation` error
/// rather than being rejected here, so both schemes report failures the same
/// way.
#[tauri::command]
pub(crate) async fn open_embedded_terminal(
    state: State<'_, AppState>,
    registry: State<'_, TerminalRegistry>,
    location: LocationDto,
    columns: u16,
    rows: u16,
    shell_integration: bool,
    channel: Channel<TerminalEvent>,
) -> Result<String, TerminalError> {
    let location_uri = location.uri.clone();
    let native_path = fm_domain::Location::from(location).to_native_path().ok();
    let request = OpenTerminal {
        location_uri: &location_uri,
        native_path: native_path.as_deref(),
        size: TerminalSize { columns, rows },
        shell_integration,
        owner: None,
    };
    let sink = Box::new(move |event| channel.send(event).is_ok());
    let attachment = registry.open(&state.service, request, sink).await?;
    Ok(attachment.session)
}

/// Ends one embedded terminal session, so its shell can restart with command-block integration
/// (task 0333). Returns whether the session existed.
#[tauri::command]
pub(crate) fn close_embedded_terminal(
    registry: State<'_, TerminalRegistry>,
    session_id: String,
) -> bool {
    registry.close(&session_id)
}

#[tauri::command]
pub(crate) async fn write_embedded_terminal(
    registry: State<'_, TerminalRegistry>,
    session_id: String,
    data: Vec<u8>,
) -> Result<(), TerminalError> {
    registry.write(&session_id, &data).await
}

#[tauri::command]
pub(crate) async fn resize_embedded_terminal(
    registry: State<'_, TerminalRegistry>,
    session_id: String,
    columns: u16,
    rows: u16,
) -> Result<(), TerminalError> {
    registry
        .resize(&session_id, TerminalSize { columns, rows })
        .await
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum NativeDragError {
    #[error("native file dragging is unavailable on this platform")]
    Unsupported,
    #[error("at least one file is required to start a native drag")]
    EmptySelection,
    #[error("cannot drag `{uri}` as a native file: {reason}")]
    InvalidLocation { uri: String, reason: String },
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[error("failed to schedule native drag: {0}")]
    Schedule(String),
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[error("failed to start native drag: {0}")]
    Start(String),
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[error("native drag ended without a completion callback")]
    CompletionLost,
}

impl serde::Serialize for NativeDragError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PlatformContextMenuError {
    #[error("the platform context menu is unavailable")]
    Unsupported,
    #[error("at least one file is required to open the platform context menu")]
    EmptySelection,
    #[error("cannot expose `{uri}` to the platform context menu: {reason}")]
    InvalidLocation { uri: String, reason: String },
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[error("failed to schedule the platform context menu: {0}")]
    Schedule(String),
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[error("failed to open the platform context menu: {0}")]
    Open(String),
}

impl serde::Serialize for PlatformContextMenuError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

fn platform_context_menu_paths(
    locations: Vec<LocationDto>,
) -> Result<Vec<std::path::PathBuf>, PlatformContextMenuError> {
    if locations.is_empty() {
        return Err(PlatformContextMenuError::EmptySelection);
    }
    locations
        .into_iter()
        .map(|dto| {
            let uri = dto.uri.clone();
            fm_domain::Location::from(dto)
                .to_native_path()
                .map_err(|error| PlatformContextMenuError::InvalidLocation {
                    uri,
                    reason: error.to_string(),
                })
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenWithApplication {
    name: String,
    path: PathBuf,
}

#[tauri::command]
pub(crate) async fn list_open_with_applications(
    location: LocationDto,
) -> Result<Vec<OpenWithApplication>, CommandFailure> {
    let path = fm_domain::Location::from(location)
        .to_native_path()
        .map_err(CommandFailure::platform)?;
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            fm_platform_macos::open_with_applications(&path)
                .map(|apps| {
                    apps.into_iter()
                        .map(|(name, path)| OpenWithApplication { name, path })
                        .collect()
                })
                .map_err(CommandFailure::platform)
        })
        .await
        .map_err(CommandFailure::platform)?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Err(CommandFailure::new(
            "unsupportedPlatform",
            "Open With applications are unavailable on this platform",
        ))
    }
}

#[tauri::command]
pub(crate) async fn open_with_application(
    location: LocationDto,
    application_path: PathBuf,
) -> Result<(), CommandFailure> {
    let path = fm_domain::Location::from(location)
        .to_native_path()
        .map_err(CommandFailure::platform)?;
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            fm_platform_macos::open_with_application(&path, &application_path)
                .map_err(CommandFailure::platform)
        })
        .await
        .map_err(CommandFailure::platform)?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, application_path);
        Err(CommandFailure::new(
            "unsupportedPlatform",
            "Open With applications are unavailable on this platform",
        ))
    }
}

#[tauri::command]
pub(crate) async fn open_with_any_application(location: LocationDto) -> Result<(), CommandFailure> {
    let path = fm_domain::Location::from(location)
        .to_native_path()
        .map_err(CommandFailure::platform)?;
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            fm_platform_macos::open_with_any_application(&path).map_err(CommandFailure::platform)
        })
        .await
        .map_err(CommandFailure::platform)?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Err(CommandFailure::new(
            "unsupportedPlatform",
            "Open With applications are unavailable on this platform",
        ))
    }
}

fn native_drag_paths(
    locations: Vec<LocationDto>,
) -> Result<Vec<std::path::PathBuf>, NativeDragError> {
    if locations.is_empty() {
        return Err(NativeDragError::EmptySelection);
    }
    locations
        .into_iter()
        .map(|dto| {
            let uri = dto.uri.clone();
            fm_domain::Location::from(dto)
                .to_native_path()
                .map_err(|error| NativeDragError::InvalidLocation {
                    uri,
                    reason: error.to_string(),
                })
        })
        .collect()
}

/// Converts native paths supplied by Finder/Explorer into validated local locations.
#[tauri::command]
pub(crate) fn native_drag_locations(
    paths: Vec<std::path::PathBuf>,
) -> Result<Vec<LocationDto>, NativeDragError> {
    if paths.is_empty() {
        return Err(NativeDragError::EmptySelection);
    }
    paths
        .into_iter()
        .map(|path| {
            fm_domain::Location::from_native_path(&path)
                .map(Into::into)
                .map_err(|error| NativeDragError::InvalidLocation {
                    uri: path.display().to_string(),
                    reason: error.to_string(),
                })
        })
        .collect()
}

/// Opens the OS-populated Services (macOS) or Send To (Windows) submenu for a local selection.
#[tauri::command]
pub(crate) async fn show_platform_context_menu<R: Runtime>(
    state: State<'_, AppState>,
    app: AppHandle<R>,
    locations: Vec<LocationDto>,
) -> Result<(), PlatformContextMenuError> {
    if !state.service.runtime_capabilities().platform_context_menu {
        return Err(PlatformContextMenuError::Unsupported);
    }
    let paths = platform_context_menu_paths(locations)?;

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            #[cfg(target_os = "macos")]
            let result = fm_platform_macos::show_services_menu(&paths);
            #[cfg(target_os = "windows")]
            let result = fm_platform_windows::show_send_to_menu(&paths);
            let _ = sender
                .send(result.map_err(|error| PlatformContextMenuError::Open(error.to_string())));
        })
        .map_err(|error| PlatformContextMenuError::Schedule(error.to_string()))?;
        receiver
            .await
            .map_err(|error| PlatformContextMenuError::Schedule(error.to_string()))?
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, paths);
        Err(PlatformContextMenuError::Unsupported)
    }
}

/// Standard Edit-menu command the frontend could not handle as a page keydown.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum NativeEditCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum NativeEditCommandError {
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    #[error("native edit commands are unavailable on this platform")]
    Unsupported,
    #[cfg(target_os = "macos")]
    #[error("failed to perform the native edit command: {0}")]
    Perform(String),
}

impl serde::Serialize for NativeEditCommandError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

/// Forwards an Edit-menu command to the macOS responder chain (text fields, editors) after the
/// frontend's replayed keydown left it unhandled; see `fm_platform_macos::perform_standard_edit_command`.
#[tauri::command]
pub(crate) async fn perform_native_edit_command<R: Runtime>(
    app: AppHandle<R>,
    command: NativeEditCommand,
) -> Result<(), NativeEditCommandError> {
    #[cfg(target_os = "macos")]
    {
        use fm_platform_macos::StandardEditCommand;
        let command = match command {
            NativeEditCommand::Cut => StandardEditCommand::Cut,
            NativeEditCommand::Copy => StandardEditCommand::Copy,
            NativeEditCommand::Paste => StandardEditCommand::Paste,
            NativeEditCommand::SelectAll => StandardEditCommand::SelectAll,
        };
        let (sender, receiver) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let result = fm_platform_macos::perform_standard_edit_command(command)
                .map(|_| ())
                .map_err(|error| NativeEditCommandError::Perform(error.to_string()));
            let _ = sender.send(result);
        })
        .map_err(|error| NativeEditCommandError::Perform(error.to_string()))?;
        receiver
            .await
            .map_err(|error| NativeEditCommandError::Perform(error.to_string()))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, command);
        Err(NativeEditCommandError::Unsupported)
    }
}

/// Starts a Finder/Explorer file-reference drag from the current desktop window.
#[tauri::command]
pub(crate) async fn start_native_drag<R: Runtime>(
    state: State<'_, AppState>,
    app: AppHandle<R>,
    window: Window<R>,
    locations: Vec<LocationDto>,
) -> Result<(), NativeDragError> {
    if !state.service.runtime_capabilities().native_drag_out {
        return Err(NativeDragError::Unsupported);
    }
    let paths = native_drag_paths(locations)?;

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let (done_sender, done_receiver) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let done_sender = std::sync::Mutex::new(Some(done_sender));
            let result = drag::start_drag(
                &window,
                drag::DragItem::Files(paths),
                drag::Image::Raw(include_bytes!("../icons/32x32.png").to_vec()),
                move |_, _| {
                    if let Some(sender) = done_sender
                        .lock()
                        .expect("native drag callback lock")
                        .take()
                    {
                        let _ = sender.send(());
                    }
                },
                drag::Options {
                    mode: drag::DragMode::CopyMove,
                    ..drag::Options::default()
                },
            )
            .map_err(|error| NativeDragError::Start(error.to_string()));
            let _ = sender.send(result);
        })
        .map_err(|error| NativeDragError::Schedule(error.to_string()))?;
        receiver
            .await
            .map_err(|error| NativeDragError::Schedule(error.to_string()))??;
        done_receiver
            .await
            .map_err(|_| NativeDragError::CompletionLost)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, window, paths);
        Err(NativeDragError::Unsupported)
    }
}

/// Paints the native window caption to match the application chrome.
///
/// Windows draws the caption itself and only follows the light/dark system theme, so without
/// this the title bar sits at the OS chrome colour rather than the app's surface colour. macOS
/// draws its caption over our own reserved row already, and Linux caption colours are the
/// compositor's business, so both are deliberate no-ops.
#[tauri::command]
pub(crate) fn set_caption_colours<R: Runtime>(
    window: Window<R>,
    background: String,
    foreground: String,
) {
    #[cfg(target_os = "windows")]
    {
        let (Some(caption), Some(text)) = (colorref(&background), colorref(&foreground)) else {
            return;
        };
        let Ok(handle) = window.hwnd() else { return };
        fm_platform_windows::set_caption_colours(handle.0 as isize, caption, text);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, background, foreground);
    }
}

/// Switches Windows to the frontend-owned title bar, which lets the menu share the app's
/// themed surface instead of occupying a separate native `HMENU` band.
#[tauri::command]
pub(crate) fn set_window_decorations<R: Runtime>(window: Window<R>, decorations: bool) {
    #[cfg(target_os = "windows")]
    {
        let _ = window.set_decorations(decorations);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, decorations);
    }
}

/// Opens the WebView developer console. The `devtools` Cargo feature keeps it available in
/// release builds, where it is otherwise compiled out.
#[tauri::command]
pub(crate) fn open_devtools<R: Runtime>(webview_window: tauri::WebviewWindow<R>) {
    webview_window.open_devtools();
}

/// Returns the desktop diagnostics snapshot without requiring an HTTP server in the Tauri host.
#[tauri::command]
pub(crate) async fn get_diagnostics(
    state: State<'_, AppState>,
) -> Result<DiagnosticsDto, ApplicationErrorDto> {
    let plugins = state.service.list_plugins();
    let operations = state.service.list_operations();
    let mut queued_count = 0;
    let mut running_count = 0;
    let mut paused_count = 0;
    let mut completed_count = 0;
    for operation in operations {
        match operation.state {
            fm_transport_dto::OperationStateDto::Queued => queued_count += 1,
            fm_transport_dto::OperationStateDto::Running
            | fm_transport_dto::OperationStateDto::Planning
            | fm_transport_dto::OperationStateDto::Cancelling
            | fm_transport_dto::OperationStateDto::WaitingForConflictResolution => {
                running_count += 1
            }
            fm_transport_dto::OperationStateDto::Paused => paused_count += 1,
            fm_transport_dto::OperationStateDto::Completed
            | fm_transport_dto::OperationStateDto::CompletedWithWarnings => completed_count += 1,
            _ => {}
        }
    }
    Ok(DiagnosticsDto {
        frontend_version: env!("CARGO_PKG_VERSION").to_owned(),
        backend_version: env!("CARGO_PKG_VERSION").to_owned(),
        tauri_version: None,
        platform: "Windows".to_owned(),
        runtime_capabilities: state
            .service
            .runtime_capabilities_with_semantic_components()
            .await,
        connection_state: ConnectionStateDto {
            connected: true,
            last_event_received: None,
            uptime_seconds: 0,
            events_received: 0,
            status_message: "Desktop channel active".to_owned(),
        },
        loaded_plugins: plugins
            .into_iter()
            .map(|plugin| PluginStatusDto {
                plugin_id: plugin.id,
                name: plugin.name,
                enabled: plugin.enabled,
                version: plugin.version,
                error_count: 0,
            })
            .collect(),
        recent_errors: state.diagnostic_errors.recent(),
        operation_queue_status: OperationQueueStatusDto {
            queued_count,
            running_count,
            paused_count,
            completed_count,
            total_pending_size: 0,
        },
    })
}

/// Retains one redacted frontend error and writes it to the rolling desktop log.
#[tauri::command]
pub(crate) fn record_frontend_diagnostic(state: State<'_, AppState>, error: DiagnosticErrorDto) {
    let error = state.diagnostic_errors.record_frontend(error);
    tracing::error!(
        target: "frontend",
        code = %error.code,
        context = error.context.as_deref().unwrap_or_default(),
        message = %error.message,
        "frontend diagnostic"
    );
}

/// Writes one frontend-measured slow operation to the rolling desktop log (target `fm_perf`), so a
/// UI stall (for example the Settings dialog opening slowly) can be lined up with backend activity.
#[tauri::command]
pub(crate) fn log_perf_event(name: String, duration_ms: f64, detail: String) {
    if name.starts_with("stat-") {
        tracing::info!(
            target: "fm_perf",
            op = "frontend_stat",
            name = %name,
            detail = %detail,
            "frontend statistics"
        );
    } else {
        tracing::warn!(
            target: "fm_perf",
            op = "frontend_slow",
            name = %name,
            duration_ms,
            detail = %detail,
            "frontend reported a slow operation"
        );
    }
}

/// Converts a `#rgb`/`#rrggbb` CSS colour into a Win32 `COLORREF` (`0x00bbggrr`).
#[cfg(target_os = "windows")]
fn colorref(css: &str) -> Option<u32> {
    let digits = css.trim().strip_prefix('#')?;
    let expanded = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => digits.to_owned(),
        _ => return None,
    };
    let red = u32::from_str_radix(&expanded[0..2], 16).ok()?;
    let green = u32::from_str_radix(&expanded[2..4], 16).ok()?;
    let blue = u32::from_str_radix(&expanded[4..6], 16).ok()?;
    Some((blue << 16) | (green << 8) | red)
}

/// Publishes local files on the system clipboard (task 0247). Returns
/// `false` when the selection stays internal to Procyon.
#[tauri::command]
pub(crate) async fn write_os_clipboard_files(
    state: State<'_, AppState>,
    locations: Vec<LocationDto>,
) -> Result<bool, ApplicationErrorDto> {
    let locations = locations
        .into_iter()
        .map(fm_domain::Location::from)
        .collect::<Vec<_>>();
    state
        .service
        .write_os_clipboard_files(&locations)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads local files referenced on the system clipboard (task 0247).
#[tauri::command]
pub(crate) async fn read_os_clipboard_files(
    state: State<'_, AppState>,
) -> Result<Vec<LocationDto>, ApplicationErrorDto> {
    state
        .service
        .read_os_clipboard_files()
        .await
        .map(|locations| locations.into_iter().map(LocationDto::from).collect())
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Caches an archive password for the lifetime of this desktop backend session.
    [async result] cache_archive_password(request: ArchiveCredentialRequestDto) -> ();
}

service_command! {
/// Applies the archive password the person asked to remember, if there is one (task 0498).
    [async result] use_remembered_archive_password(request: fm_transport_dto::RememberedArchivePasswordRequestDto) -> fm_transport_dto::RememberedArchivePasswordDto;
}

service_command! {
/// Lists nested archives with changes that are not yet written back to their container.
    [sync plain] list_archive_edits() -> Vec<ArchiveEditDto> = archive_edits();
}

service_command! {
/// Writes a nested archive's pending changes into its container, or discards them.
    [async result] resolve_archive_edit(request: ResolveArchiveEditRequestDto) -> ();
}

/// Starts one ordered EventBus-to-IPC channel subscription for this window.
#[tauri::command]
pub(crate) fn subscribe_events<R: Runtime>(
    state: State<'_, AppState>,
    subscriptions: State<'_, EventSubscriptionRegistry>,
    window: Window<R>,
    on_event: Channel<String>,
) -> Uuid {
    let id = subscriptions.subscribe(
        state.service.event_bus(),
        window.label().to_owned(),
        on_event,
    );
    state.service.republish_pending_operation_conflicts();
    id
}

/// Releases a desktop event subscription created by [`subscribe_events`].
#[tauri::command]
pub(crate) fn unsubscribe_events(
    subscriptions: State<'_, EventSubscriptionRegistry>,
    subscription_id: Uuid,
) {
    subscriptions.unsubscribe(subscription_id);
}

/// Reports the capabilities available for the current runtime and platform
/// (spec §21), identical in shape to `GET /api/v1/runtime`.
#[tauri::command]
pub(crate) async fn get_runtime_capabilities(
    state: State<'_, AppState>,
) -> Result<RuntimeCapabilitiesDto, ApplicationErrorDto> {
    Ok(state
        .service
        .runtime_capabilities_with_semantic_components()
        .await)
}

fn semantic_component_error(
    error: fm_application::semantic_components::SemanticComponentError,
) -> SemanticComponentErrorDto {
    semantic_component_error_to_dto(error, Uuid::new_v4())
}

/// Reports semantic component authority and supported operations.
#[tauri::command]
pub(crate) async fn get_semantic_component_capabilities(
    state: State<'_, AppState>,
) -> Result<SemanticComponentCapabilitiesDto, SemanticComponentErrorDto> {
    Ok(state.service.semantic_component_capabilities_dto().await)
}

/// Runs OCR-service work that can block (it may launch `ocrmypdf --version` or write the policy
/// file) on a worker thread. Synchronous Tauri commands run on the main thread, where a blocked
/// call freezes the whole window, so these commands are `async` and delegate here.
async fn run_ocr_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, fm_application::semantic_ocr::SemanticOcrError> + Send + 'static,
) -> Result<T, SemanticOcrErrorDto> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| {
            fm_application::semantic_ocr::SemanticOcrError::Persist(format!(
                "the OCR task did not complete: {error}"
            ))
        })
        .and_then(|result| result)
        .map_err(semantic_ocr_error_to_dto)
}

/// Reports safe OCRmyPDF discovery, explicit consent, reported files, and jobs.
///
/// The availability probe launches `ocrmypdf --version` whenever its short cache has expired, which
/// takes seconds on a cold start, so this must never run on the main thread.
#[tauri::command]
pub(crate) async fn get_semantic_ocr_status(
    state: State<'_, AppState>,
) -> Result<SemanticOcrStatusDto, SemanticOcrErrorDto> {
    let service = std::sync::Arc::clone(&state.service);
    let status = run_ocr_blocking(move || Ok(service.semantic_ocr_status())).await?;
    Ok(semantic_ocr_status_to_dto(status))
}

/// Persists explicit OCR remediation consent and retires a stale worker.
#[tauri::command]
pub(crate) async fn set_semantic_ocr_consent(
    state: State<'_, AppState>,
    request: SetSemanticOcrConsentRequestDto,
) -> Result<SemanticOcrStatusDto, SemanticOcrErrorDto> {
    state
        .service
        .set_semantic_ocr_consent(request.enabled)
        .await
        .map(semantic_ocr_status_to_dto)
        .map_err(semantic_ocr_error_to_dto)
}

/// Persists the opt-in to replace original PDFs with their OCR'd version.
#[tauri::command]
pub(crate) async fn set_semantic_ocr_replace_original(
    state: State<'_, AppState>,
    request: SetSemanticOcrReplaceOriginalRequestDto,
) -> Result<SemanticOcrStatusDto, SemanticOcrErrorDto> {
    state
        .service
        .set_semantic_ocr_replace_original(request.enabled)
        .await
        .map(semantic_ocr_status_to_dto)
        .map_err(semantic_ocr_error_to_dto)
}

/// Starts bounded background remediation for one explicit scope.
#[tauri::command]
pub(crate) async fn start_semantic_ocr_remediation(
    state: State<'_, AppState>,
    request: StartSemanticOcrRemediationRequestDto,
) -> Result<SemanticOcrJobDto, SemanticOcrErrorDto> {
    let scope = remediation_scope_from_dto(request).map_err(semantic_ocr_error_to_dto)?;
    let service = std::sync::Arc::clone(&state.service);
    run_ocr_blocking(move || service.start_semantic_ocr_remediation(scope))
        .await
        .map(semantic_ocr_job_to_dto)
}

/// Cancels one queued or running OCR remediation job.
#[tauri::command]
pub(crate) async fn cancel_semantic_ocr_remediation(
    state: State<'_, AppState>,
    request: CancelSemanticOcrRemediationRequestDto,
) -> Result<SemanticOcrJobDto, SemanticOcrErrorDto> {
    let id = uuid::Uuid::parse_str(&request.job_id)
        .map(|_| OcrRemediationJobId::new(request.job_id))
        .map_err(|_| {
            semantic_ocr_error_to_dto(
                fm_application::semantic_ocr::SemanticOcrError::InvalidRequest,
            )
        })?;
    let service = std::sync::Arc::clone(&state.service);
    run_ocr_blocking(move || service.cancel_semantic_ocr_remediation(&id))
        .await
        .map(semantic_ocr_job_to_dto)
}

/// Reports semantic component lifecycle, installed versions, and disk use.
#[tauri::command]
pub(crate) async fn get_semantic_component_status(
    state: State<'_, AppState>,
) -> Result<SemanticComponentStatusDto, SemanticComponentErrorDto> {
    state
        .service
        .semantic_component_status_dto()
        .await
        .map_err(semantic_component_error)
}

/// Lists curated semantic model profiles and their exact catalog revisions.
#[tauri::command]
pub(crate) async fn list_semantic_component_profiles(
    state: State<'_, AppState>,
) -> Result<Vec<SemanticModelProfileDto>, SemanticComponentErrorDto> {
    let mut profiles = state
        .service
        .semantic_component_catalog_profiles_dto()
        .await
        .map_err(semantic_component_error)?;
    if !cfg!(feature = "semantic-gemma") {
        profiles.retain(|profile| {
            profile.profile != fm_transport_dto::SemanticProfileDto::EmbeddingGemma2
        });
    }
    Ok(profiles)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InitializeGemmaLibraryRequest {
    dimensions: u32,
    images: bool,
    audio: bool,
    video: bool,
    confirm_fresh_index: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GemmaLibrarySetup {
    dimensions: u32,
    images: bool,
    audio: bool,
    video: bool,
    image_device: &'static str,
    pdf_image_page_budget: Option<u32>,
    last_worker_device: Option<&'static str>,
}

fn last_gemma_worker_device(marker: Option<&Path>) -> std::io::Result<Option<&'static str>> {
    let Some(runtime) = marker
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(|root| root.join("worker-runtime/gemma-backend"))
    else {
        return Ok(None);
    };
    let backend = match std::fs::read_to_string(runtime) {
        Ok(backend) => backend,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if backend.starts_with("google/embeddinggemma-2 (FP32 Metal)") {
        Ok(Some("metal"))
    } else if backend.starts_with("google/embeddinggemma-2 (native CPU)") {
        // Must match the worker's `GEMMA_FORCED_CPU_STATUS`, which the desktop
        // host cannot link without the native inference stack.
        Ok(Some(
            if backend.contains("[CPU forced by PROCYON_GEMMA_FORCE_CPU]") {
                "cpuForced"
            } else {
                "cpu"
            },
        ))
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "unrecognized Gemma worker backend",
        ))
    }
}

/// Reads the choices of an existing library; the setup form must not alter them.
#[tauri::command]
pub(crate) async fn get_semantic_gemma_library_setup(
    state: State<'_, AppState>,
) -> Result<Option<GemmaLibrarySetup>, SemanticLibraryErrorDto> {
    let last_worker_device = last_gemma_worker_device(
        state
            .service
            .semantic_indexing_policy()
            .reindex_pending_marker(),
    )
    .map_err(|error| {
        tracing::error!(%error, "Gemma worker backend status could not be read");
        semantic_library_error(
            fm_application::semantic_library::SemanticLibraryError::StateUnavailable,
        )
    })?;
    state
        .service
        .semantic_gemma_library_setup()
        .await
        .map(|setup| {
            setup.map(|setup| GemmaLibrarySetup {
                dimensions: setup.dimensions,
                images: setup.media.images,
                audio: setup.media.audio,
                video: setup.media.video,
                image_device: setup.image_device,
                pdf_image_page_budget: setup.pdf_image_page_budget,
                last_worker_device,
            })
        })
        .map_err(semantic_library_error)
}

/// Creates an empty, immutable Gemma library without touching the E5 library.
#[tauri::command]
pub(crate) async fn initialize_semantic_gemma_library(
    state: State<'_, AppState>,
    request: InitializeGemmaLibraryRequest,
) -> Result<(), SemanticLibraryErrorDto> {
    if !cfg!(feature = "semantic-gemma") {
        return Err(semantic_library_error(
            fm_application::semantic_library::SemanticLibraryError::Unavailable,
        ));
    }
    state
        .service
        .initialize_semantic_gemma_library(
            request.dimensions,
            fm_semantic_library::GemmaMediaSelection {
                images: request.images,
                audio: request.audio,
                video: request.video,
            },
            request.confirm_fresh_index,
        )
        .await
        .map_err(semantic_library_error)
}

/// Creates a complete signed installation disclosure before consent.
#[tauri::command]
pub(crate) async fn create_semantic_component_installation_offer(
    state: State<'_, AppState>,
    request: CreateSemanticInstallationOfferRequestDto,
) -> Result<SemanticInstallationOfferDto, SemanticComponentErrorDto> {
    if !cfg!(feature = "semantic-gemma")
        && request.profile == fm_transport_dto::SemanticProfileDto::EmbeddingGemma2
    {
        return Err(semantic_component_error(
            fm_application::semantic_components::SemanticComponentError::Unavailable,
        ));
    }
    state
        .service
        .create_semantic_component_installation_offer(request)
        .await
        .map_err(semantic_component_error)
}

/// Explicitly accepts and installs one previously disclosed offer.
#[tauri::command]
pub(crate) async fn accept_semantic_component_installation_offer(
    state: State<'_, AppState>,
    request: AcceptSemanticInstallationOfferRequestDto,
) -> Result<SemanticInstallReceiptDto, SemanticComponentErrorDto> {
    state
        .service
        .accept_semantic_component_installation_offer(request)
        .await
        .map_err(semantic_component_error)
}

/// Pauses semantic indexing without uninstalling components.
#[tauri::command]
pub(crate) async fn pause_semantic_component_indexing(
    state: State<'_, AppState>,
) -> Result<(), SemanticComponentErrorDto> {
    state
        .service
        .semantic_component_pause_indexing()
        .await
        .map_err(semantic_component_error)
}

/// Resumes explicitly paused semantic indexing.
#[tauri::command]
pub(crate) async fn resume_semantic_component_indexing(
    state: State<'_, AppState>,
) -> Result<(), SemanticComponentErrorDto> {
    state
        .service
        .semantic_component_resume_indexing()
        .await
        .map_err(semantic_component_error)
}

/// Inventories every index record derived from one semantic enrolment.
#[tauri::command]
pub(crate) async fn create_semantic_component_index_removal_plan(
    state: State<'_, AppState>,
    request: CreateSemanticIndexRemovalPlanRequestDto,
) -> Result<SemanticIndexRemovalPlanDto, SemanticComponentErrorDto> {
    state
        .service
        .create_semantic_component_index_removal_plan(request)
        .await
        .map_err(semantic_component_error)
}

/// Confirms one live authoritative semantic-index removal plan.
#[tauri::command]
pub(crate) async fn confirm_semantic_component_index_removal(
    state: State<'_, AppState>,
    request: ConfirmSemanticIndexRemovalRequestDto,
) -> Result<SemanticIndexRemovalReceiptDto, SemanticComponentErrorDto> {
    state
        .service
        .confirm_semantic_component_index_removal(request)
        .await
        .map_err(semantic_component_error)
}

/// Moves the semantic-data root through pause-copy-verify-switch.
#[tauri::command]
pub(crate) async fn move_semantic_component_data(
    state: State<'_, AppState>,
    request: MoveSemanticDataRequestDto,
) -> Result<SemanticDataMoveReceiptDto, SemanticComponentErrorDto> {
    state
        .service
        .move_semantic_component_data(request)
        .await
        .map_err(semantic_component_error)
}

/// Uninstalls semantic components with an explicit index-data decision.
#[tauri::command]
pub(crate) async fn uninstall_semantic_components(
    state: State<'_, AppState>,
    request: UninstallSemanticComponentsRequestDto,
) -> Result<SemanticUninstallReceiptDto, SemanticComponentErrorDto> {
    state
        .service
        .uninstall_semantic_components(request)
        .await
        .map_err(semantic_component_error)
}

/// Installs the newest compatible signed worker patch, when available.
#[tauri::command]
pub(crate) async fn install_semantic_component_worker_patch(
    state: State<'_, AppState>,
    request: InstallSemanticWorkerPatchRequestDto,
) -> Result<SemanticWorkerPatchResponseDto, SemanticComponentErrorDto> {
    state
        .service
        .install_semantic_component_worker_patch(request)
        .await
        .map_err(semantic_component_error)
}

/// Validates an expert local model and creates a confirmation-gated migration.
#[tauri::command]
pub(crate) async fn import_semantic_component_local_model(
    state: State<'_, AppState>,
    request: ImportSemanticLocalModelRequestDto,
) -> Result<SemanticModelMigrationPlanDto, SemanticComponentErrorDto> {
    state
        .service
        .import_semantic_component_local_model(request)
        .await
        .map_err(semantic_component_error)
}

/// Plans migration to a signed-catalog model resolution.
#[tauri::command]
pub(crate) async fn plan_semantic_component_model_migration(
    state: State<'_, AppState>,
    request: PlanSemanticModelMigrationRequestDto,
) -> Result<SemanticModelMigrationPlanDto, SemanticComponentErrorDto> {
    state
        .service
        .plan_semantic_component_model_migration(request)
        .await
        .map_err(semantic_component_error)
}

/// Confirms and begins one previously returned model migration plan.
#[tauri::command]
pub(crate) async fn confirm_semantic_component_model_migration(
    state: State<'_, AppState>,
    request: ConfirmSemanticModelMigrationRequestDto,
) -> Result<SemanticModelMigrationProgressDto, SemanticComponentErrorDto> {
    state
        .service
        .confirm_semantic_component_model_migration(request)
        .await
        .map_err(semantic_component_error)
}

/// Persists a resumable model migration checkpoint.
#[tauri::command]
pub(crate) async fn checkpoint_semantic_component_model_migration(
    state: State<'_, AppState>,
    request: CheckpointSemanticModelMigrationRequestDto,
) -> Result<SemanticModelMigrationProgressDto, SemanticComponentErrorDto> {
    state
        .service
        .checkpoint_semantic_component_model_migration(request)
        .await
        .map_err(semantic_component_error)
}

/// Completes and activates one fully reindexed model migration.
#[tauri::command]
pub(crate) async fn complete_semantic_component_model_migration(
    state: State<'_, AppState>,
    request: CompleteSemanticModelMigrationRequestDto,
) -> Result<SemanticModelSelectionDto, SemanticComponentErrorDto> {
    state
        .service
        .complete_semantic_component_model_migration(request)
        .await
        .map_err(semantic_component_error)
}

fn semantic_library_error(
    error: fm_application::semantic_library::SemanticLibraryError,
) -> SemanticLibraryErrorDto {
    semantic_library_error_to_dto(error, Uuid::new_v4())
}

/// Authority of every desktop semantic-library call.
///
/// A Tauri command already runs as the signed-in local user of this device, so
/// the host itself is the principal. Nothing in the invoke payload contributes
/// to it.
const fn desktop_semantic_access() -> fm_application::semantic_library::SemanticAccessContext {
    fm_application::semantic_library::SemanticAccessContext::Host
}

/// Reports semantic-library authority and operations.
#[tauri::command]
pub(crate) async fn get_semantic_library_capabilities(
    state: State<'_, AppState>,
) -> Result<SemanticLibraryCapabilitiesDto, SemanticLibraryErrorDto> {
    Ok(state
        .service
        .semantic_library_capabilities_dto(&desktop_semantic_access())
        .await)
}

/// Reports safe semantic-library policy, catalog, and runtime state.
#[tauri::command]
pub(crate) async fn get_semantic_library_status(
    state: State<'_, AppState>,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .semantic_library_status_dto(&desktop_semantic_access())
        .await
        .map_err(semantic_library_error)
}

#[tauri::command]
pub(crate) async fn update_gemma_media(
    state: State<'_, AppState>,
    request: UpdateGemmaMediaRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .update_gemma_media_dto(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

service_command! {
    [async result] list_semantic_vocabularies() -> Vec<SemanticVocabularyDto> = list_semantic_vocabularies(&desktop_semantic_access());
}

service_command! {
    [async result] get_theme_gaps(request: ThemeGapsRequestDto) -> ThemeGapsDto = get_theme_gaps(&desktop_semantic_access(), request);
}

service_command! {
    [async result] propose_theme_concept(request: ProposeThemeConceptRequestDto) -> ProposedConceptDto = propose_theme_concept(&desktop_semantic_access(), request);
}

service_command! {
    [async result] inspect_semantic_vocabulary(request: ImportSemanticVocabularyRequestDto) -> SkosDocumentDto = inspect_semantic_vocabulary(&desktop_semantic_access(), request);
}

service_command! {
    [async result] import_semantic_vocabulary(request: ImportSemanticVocabularyRequestDto) -> SemanticVocabularyDto = import_semantic_vocabulary(&desktop_semantic_access(), request);
}

service_command! {
    [async result] update_semantic_vocabulary_labelling(request: UpdateSemanticVocabularyLabellingRequestDto) -> SemanticVocabularyDto = update_semantic_vocabulary_labelling(&desktop_semantic_access(), request);
}

service_command! {
    [async result] export_semantic_vocabulary(request: VocabularyIdRequestDto) -> ExportSemanticVocabularyResponseDto = export_semantic_vocabulary(&desktop_semantic_access(), &request.vocabulary_id);
}

service_command! {
    [async result] attach_semantic_vocabulary(request: AttachSemanticVocabularyRequestDto) -> SemanticVocabularyDto = attach_semantic_vocabulary(&desktop_semantic_access(), request);
}

service_command! {
    [async result] review_semantic_concept_candidate(request: ReviewConceptCandidateRequestDto) -> SemanticVocabularyDto = review_semantic_concept_candidate(&desktop_semantic_access(), request);
}

service_command! {
    [async result] delete_semantic_vocabulary(request: DeleteSemanticVocabularyRequestDto) -> DeleteSemanticVocabularyImpactDto = delete_semantic_vocabulary(&desktop_semantic_access(), request);
}

/// Reports consent for the active workspace folder.
#[tauri::command]
pub(crate) async fn get_semantic_folder_status(
    state: State<'_, AppState>,
    request: GetSemanticFolderStatusRequestDto,
) -> Result<SemanticFolderStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .semantic_folder_status_dto(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Lists the keys of a visible JSON Lines file and suggests which to index.
#[tauri::command]
pub(crate) async fn inspect_semantic_jsonl_file(
    state: State<'_, AppState>,
    request: InspectSemanticJsonlRequestDto,
) -> Result<SemanticJsonlInspectionDto, SemanticLibraryErrorDto> {
    state
        .service
        .inspect_semantic_jsonl_file(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Creates a bounded enrolment disclosure.
#[tauri::command]
pub(crate) async fn preview_semantic_enrolment(
    state: State<'_, AppState>,
    request: PreviewSemanticEnrolmentRequestDto,
) -> Result<SemanticEnrolmentPreviewDto, SemanticLibraryErrorDto> {
    state
        .service
        .preview_semantic_enrolment(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Confirms one live enrolment disclosure.
#[tauri::command]
pub(crate) async fn confirm_semantic_enrolment(
    state: State<'_, AppState>,
    request: ConfirmSemanticEnrolmentRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .confirm_semantic_enrolment(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Re-reads an enrolled folder and re-runs its indexing, so files that failed to index or now
/// need OCR are tried again. Runs in the background; the status updates as it progresses.
#[tauri::command]
pub(crate) async fn rescan_semantic_root(
    state: State<'_, AppState>,
    root_id: String,
) -> Result<(), SemanticLibraryErrorDto> {
    state
        .service
        .rescan_semantic_root(&desktop_semantic_access(), &root_id)
        .await
        .map_err(semantic_library_error)
}

/// Accepts the indexing failures listed for an enrolled folder so they disappear.
#[tauri::command]
pub(crate) async fn dismiss_semantic_failed_sources(
    state: State<'_, AppState>,
    root_id: String,
) -> Result<(), SemanticLibraryErrorDto> {
    let Some(root_id) = root_id.parse().ok() else {
        return Err(semantic_library_error(
            fm_application::semantic_library::SemanticLibraryError::InvalidRequest,
        ));
    };
    state.service.semantic_dismiss_failed_sources(root_id);
    Ok(())
}

/// Creates an authoritative destructive exclusion plan.
#[tauri::command]
pub(crate) async fn plan_semantic_exclusion(
    state: State<'_, AppState>,
    request: PlanSemanticExclusionRequestDto,
) -> Result<SemanticExclusionPlanDto, SemanticLibraryErrorDto> {
    state
        .service
        .plan_semantic_exclusion(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Confirms one live exclusion plan.
#[tauri::command]
pub(crate) async fn confirm_semantic_exclusion(
    state: State<'_, AppState>,
    request: ConfirmSemanticExclusionRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .confirm_semantic_exclusion(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Resumes incomplete or failed cleanup.
#[tauri::command]
pub(crate) async fn resume_semantic_cleanup(
    state: State<'_, AppState>,
    request: ResumeSemanticCleanupRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .resume_semantic_cleanup(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Pauses ingestion without removing consent or indexed data.
#[tauri::command]
pub(crate) async fn pause_semantic_library(
    state: State<'_, AppState>,
    request: SemanticLibraryRevisionRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .pause_semantic_library(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Resumes semantic ingestion.
#[tauri::command]
pub(crate) async fn resume_semantic_library(
    state: State<'_, AppState>,
    request: SemanticLibraryRevisionRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .resume_semantic_library(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Replaces fixed reason-based root eligibility overrides.
#[tauri::command]
pub(crate) async fn update_semantic_eligibility_overrides(
    state: State<'_, AppState>,
    request: UpdateSemanticEligibilityOverridesRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .update_semantic_eligibility_overrides(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Chooses the workspaces a root is available in; none selected means all.
#[tauri::command]
pub(crate) async fn update_semantic_root_workspaces(
    state: State<'_, AppState>,
    request: UpdateSemanticRootWorkspacesRequestDto,
) -> Result<SemanticLibraryStatusDto, SemanticLibraryErrorDto> {
    state
        .service
        .update_semantic_root_workspaces(&desktop_semantic_access(), request)
        .await
        .map_err(semantic_library_error)
}

/// Lists OS-managed filesystem locations through the shared application service.
#[tauri::command]
pub(crate) async fn get_system_locations(
    state: State<'_, AppState>,
) -> Result<Vec<fm_transport_dto::SystemLocationDto>, ApplicationErrorDto> {
    state
        .service
        .system_locations()
        .await
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Lists currently mounted volumes through the shared application service.
#[tauri::command]
pub(crate) async fn get_volumes(
    state: State<'_, AppState>,
) -> Result<Vec<fm_transport_dto::VolumeDto>, ApplicationErrorDto> {
    state
        .service
        .volumes()
        .await
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

service_command! {
/// What is in the system trash (task 0496).
    [async result] get_trash() -> Vec<fm_transport_dto::TrashItemDto> = trash_items();
}

/// Puts trash items back where they came from, never replacing anything.
#[tauri::command]
pub(crate) async fn restore_trash_items(
    state: State<'_, AppState>,
    request: fm_transport_dto::TrashItemsRequestDto,
) -> Result<(), ApplicationErrorDto> {
    for id in &request.ids {
        state
            .service
            .restore_trash_item(id)
            .await
            .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))?;
    }
    Ok(())
}

service_command! {
/// Permanently deletes trash items.
    [async result] purge_trash_items(request: fm_transport_dto::TrashItemsRequestDto) -> fm_transport_dto::PurgeTrashResultDto = purge_trash_items(&request.ids);
}

service_command! {
/// Saves session-only credentials into the store that has become reachable (task 0522).
    [async result] save_session_credentials() -> fm_transport_dto::RuntimeCapabilitiesDto = save_session_credentials();
}

/// The chosen folders of Procyon's own name index and how far each is (task 0564).
#[tauri::command]
pub(crate) fn get_name_index(state: tauri::State<'_, AppState>) -> fm_transport_dto::NameIndexDto {
    state.service.name_index()
}

service_command! {
/// Chooses what Procyon's own name index covers.
    [async result] configure_name_index(request: fm_transport_dto::ConfigureNameIndexDto) -> fm_transport_dto::NameIndexDto = configure_name_index(request);
}

service_command! {
/// Ejects a removable volume.
    [async result] eject_volume(request: fm_transport_dto::EjectVolumeRequestDto) -> () = eject_volume(&request.location.uri);
}

service_command! {
/// The servers found on the local network (task 0541).
    [sync plain] get_network_hosts() -> fm_transport_dto::NetworkHostsDto = network_hosts();
}

service_command! {
/// Opens a discovered SMB host in the operating system's file browser (task 0541).
    [async result] mount_network_host(host: String) -> () = mount_network_host(&host);
}

service_command! {
/// Returns the current user's home directory as a native path, for expanding a leading `~`
/// typed into an address bar.
    [sync plain] get_home_directory() -> Option<String> = home_directory();
}

service_command! {
/// Expands a leading `%NAME%` environment reference typed into an address bar.
    [sync plain] expand_environment_path(path: String) -> String = expand_environment_path(&path);
}

service_command! {
/// Returns the same native PNG bytes as `GET /api/v1/icons`.
    [sync result] get_file_icon(uri: String) -> Vec<u8> = file_icon(&uri);
}

service_command! {
/// Returns the same thumbnail bytes as `GET /api/v1/thumbnails` (JPEG, or PNG for icons)
/// (task 0134). `size` must be `"small"`, `"medium"` or `"large"`.
    [async result] get_thumbnail(uri: String, size: String, request_id: Option<Uuid>) -> Vec<u8> = thumbnail_for_request(&uri, &size, request_id);
}

service_command! {
/// Stops a `get_thumbnail` call whose row scrolled out of view (task 0500). The browser host
/// does the same by closing the request.
    [sync plain] cancel_thumbnail(request_id: Uuid) -> () = cancel_thumbnail(request_id);
}

/// The same picture as `GET /api/v1/renditions` (task 0502), sent as raw bytes because a
/// full-size one is large. `cancel_thumbnail` stops it.
#[tauri::command]
pub(crate) async fn get_image_rendition(
    state: State<'_, AppState>,
    uri: String,
    max_px: Option<u32>,
    format: String,
    request_id: Option<Uuid>,
) -> Result<tauri::ipc::Response, ApplicationErrorDto> {
    state
        .service
        .image_rendition_for_request(&uri, max_px, &format, request_id)
        .await
        .map(tauri::ipc::Response::new)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Downloads an online-only file, the same as `POST /api/v1/entries/download` (task 0164).
#[tauri::command]
pub(crate) async fn download_entry(
    state: State<'_, AppState>,
    uri: String,
) -> Result<fm_transport_dto::HydrationOutcomeDto, ApplicationErrorDto> {
    let location = fm_domain::Location::parse(&uri).map_err(|error| {
        fm_application::ApplicationError::InvalidRequest(format!("invalid `uri`: {error}"))
            .into_dto(Uuid::new_v4())
    })?;
    state
        .service
        .hydrate_entry(&location, tokio_util::sync::CancellationToken::new())
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Frees the local copy of an iCloud Drive file, the same as `POST /api/v1/entries/free-local-space`
/// (task 0164, phase 3).
#[tauri::command]
pub(crate) async fn free_local_space(
    state: State<'_, AppState>,
    uri: String,
) -> Result<(), ApplicationErrorDto> {
    let location = fm_domain::Location::parse(&uri).map_err(|error| {
        fm_application::ApplicationError::InvalidRequest(format!("invalid `uri`: {error}"))
            .into_dto(Uuid::new_v4())
    })?;
    state
        .service
        .free_local_copy(&location)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Keeps a OneDrive file on this device, the same as `POST /api/v1/entries/keep-downloaded`
/// (task 0164, phase 4).
#[tauri::command]
pub(crate) async fn keep_downloaded(
    state: State<'_, AppState>,
    uri: String,
) -> Result<(), ApplicationErrorDto> {
    let location = fm_domain::Location::parse(&uri).map_err(|error| {
        fm_application::ApplicationError::InvalidRequest(format!("invalid `uri`: {error}"))
            .into_dto(Uuid::new_v4())
    })?;
    state
        .service
        .keep_downloaded(&location)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Returns the same Finder tags as `GET /api/v1/finder-tags` (task 0136).
    [sync result] get_finder_tags(uri: String) -> FinderTagsDto = finder_tags(&uri);
}

service_command! {
/// Replaces Finder tags, same as `PUT /api/v1/finder-tags` (task 0136).
    [sync result] set_finder_tags(uri: String, request: FinderTagsDto) -> FinderTagsDto = set_finder_tags(&uri, request);
}

service_command! {
/// Returns the same Spotlight comment as `GET /api/v1/spotlight-comment`
/// (task 0136).
    [sync result] get_spotlight_comment(uri: String) -> SpotlightCommentDto = spotlight_comment(&uri);
}

service_command! {
/// Sets or clears the Spotlight comment, same as `PUT /api/v1/spotlight-comment`
/// (task 0136).
    [sync result] set_spotlight_comment(uri: String, request: SpotlightCommentDto) -> SpotlightCommentDto = set_spotlight_comment(&uri, request);
}

service_command! {
/// Returns the same settings document as `GET /api/v1/settings`.
    [sync plain] get_settings() -> SettingsDto;
}

service_command! {
/// Where each configured MCP server stands (task 0370).
    [sync plain] mcp_server_status() -> Vec<fm_transport_dto::McpServerStatusDto>;
}

service_command! {
/// Keeps a secret value of an MCP server in the credential store and returns its reference; the
/// value is never returned (task 0370).
    [async result] store_mcp_secret(request: fm_transport_dto::StoreMcpSecretRequestDto) -> fm_transport_dto::McpSecretDto;
}

/// Deletes a secret stored for an MCP server that was never saved (task 0370); a secret a saved
/// server uses is left alone. Returns whether it was deleted.
#[tauri::command]
pub(crate) async fn discard_mcp_secret(
    state: State<'_, AppState>,
    secret: Uuid,
) -> Result<bool, ApplicationErrorDto> {
    Ok(state.service.discard_mcp_secret(secret).await)
}

/// Atomically persists the same settings document as `PUT /api/v1/settings`.
#[tauri::command]
pub(crate) async fn update_settings(
    state: State<'_, AppState>,
    settings: SettingsDto,
) -> Result<SettingsDto, ApplicationErrorDto> {
    // Saving settings writes the file (and fsyncs), which took 150-400 ms in real use. A
    // synchronous command would do that on the main thread, freezing the window and holding up
    // every other synchronous command queued behind it, so it runs on a worker thread instead.
    let service = std::sync::Arc::clone(&state.service);
    tauri::async_runtime::spawn_blocking(move || {
        service
            .update_settings(settings)
            .map_err(|error| error.into_dto(Uuid::new_v4()))
    })
    .await
    .map_err(|_| fm_application::ApplicationError::Internal.into_dto(Uuid::new_v4()))?
}

/// Lists a directory through the same application service as Axum.
#[tauri::command]
pub(crate) async fn list_directory(
    state: State<'_, AppState>,
    request: ListDirectoryRequest,
) -> Result<DirectorySnapshotDto, ApplicationErrorDto> {
    let started = std::time::Instant::now();
    let result = state
        .service
        .list_directory(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()));
    tracing::debug!(
        target: "fm_perf",
        op = "tauri_list_directory",
        command_ms = started.elapsed().as_secs_f64() * 1000.0,
        "command handler finished (before IPC serialization)"
    );
    result
}

service_command! {
/// Refreshes a directory through the same application service as Axum.
    [async result] refresh_directory(request: ListDirectoryRequest) -> DirectorySnapshotDto;
}

service_command! {
/// Lists the immediate child directories of a location through the same application service as
/// Axum, for the directory-tree sidebar (task 0139).
    [async result] list_directory_children(request: ListDirectoryChildrenRequest) -> Vec<EntrySummaryDto>;
}

service_command! {
/// Navigates a pane through the same application service as Axum.
    [async result] navigate_pane(request: NavigateRequest) -> DirectorySnapshotDto;
}

/// Fetches entry metadata through the same application service as Axum.
#[tauri::command]
pub(crate) async fn get_entry_metadata(
    state: State<'_, AppState>,
    request: EntryMetadataRequest,
) -> Result<EntryMetadataDto, ApplicationErrorDto> {
    state
        .service
        .get_entry_metadata(request)
        .await
        .map(Into::into)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Marks a pane's foreground/background state through the same application
/// service as Axum (task 0109).
    [async result] set_pane_activity(request: SetPaneActivityRequest) -> ();
}

service_command! {
/// Replaces the folders watched for a workspace's directory tree, same as
/// `POST /api/v1/directories/watches` (task 0517).
    [async result] set_directory_watches(request: SetDirectoryWatchesRequest) -> ();
}

service_command! {
/// Reads one bounded byte range from a file through the same application
/// service as Axum, for the in-app large file viewer (task 0088).
    [async result] read_file_range(request: ReadFileRangeRequestDto) -> ReadFileRangeResponseDto;
}

service_command! {
    [async result] describe_video(request: DescribeVideoRequestDto) -> VideoDescriptionDto;
}

service_command! {
    [async result] read_video_subtitle(request: ReadVideoSubtitleRequestDto) -> VideoSubtitleDocumentDto;
}

service_command! {
    [async result] open_docx_preview(request: OpenDocxPreviewRequestDto) -> OpenDocxPreviewResponseDto;
}

service_command! {
    [async result] read_docx_preview_resource(request: ReadDocxPreviewResourceRequestDto) -> ReadDocxPreviewResourceResponseDto;
}

service_command! {
    [async result] close_docx_preview(request: DocxPreviewSessionRequestDto) -> ();
}

service_command! {
    [async result] open_pptx_preview(request: OpenPptxPreviewRequestDto) -> OpenPptxPreviewResponseDto;
}

service_command! {
    [async result] read_pptx_preview_pdf(request: ReadPptxPreviewPdfRequestDto) -> ReadFileRangeResponseDto;
}

service_command! {
    [async result] close_pptx_preview(request: PptxPreviewSessionRequestDto) -> ();
}

service_command! {
    [async result] open_structured_view(request: OpenStructuredViewRequestDto) -> OpenStructuredViewResponseDto;
}

service_command! {
    [async result] structured_view_status(request: StructuredViewSessionRequestDto) -> StructuredViewStatusDto;
}

service_command! {
    [async result] update_structured_view(request: UpdateStructuredViewRequestDto) -> OpenStructuredViewResponseDto;
}

service_command! {
    [async result] read_structured_rows(request: ReadStructuredRowsRequestDto) -> ReadStructuredRowsResponseDto;
}

service_command! {
    [async result] read_structured_json_window(request: ReadStructuredJsonWindowRequestDto) -> ReadStructuredJsonWindowResponseDto;
}

service_command! {
    [async result] search_structured_rows(request: SearchStructuredRowsRequestDto) -> SearchStructuredRowsResponseDto;
}

service_command! {
    [async result] close_structured_view(request: StructuredViewSessionRequestDto) -> ();
}

service_command! {
    [async result] open_sqlite_view(request: fm_transport_dto::OpenSqliteViewRequestDto) -> fm_transport_dto::OpenSqliteViewResponseDto;
}

service_command! {
    [async result] query_sqlite_view(request: fm_transport_dto::QuerySqliteViewRequestDto) -> fm_transport_dto::QuerySqliteViewResponseDto;
}

service_command! {
    [async result] close_sqlite_view(request: fm_transport_dto::SqliteViewSessionRequestDto) -> ();
}

service_command! {
    [async result] load_editable_file(request: fm_transport_dto::LoadEditableFileRequestDto) -> fm_transport_dto::LoadEditableFileResponseDto;
}

service_command! {
/// Evaluates an expression with units (task 0570).
    [async result] calculate(request: fm_transport_dto::CalculateRequestDto) -> fm_transport_dto::CalculateResponseDto;
}

service_command! {
/// Draws a website icon set into a `favicon` folder (task 0569).
    [async result] create_favicon(request: fm_transport_dto::CreateFaviconRequestDto) -> fm_transport_dto::CreateFaviconResponseDto;
}

service_command! {
/// Creates a file with the given content; refuses to replace one (task 0567).
    [async result] create_file_with_content(request: fm_transport_dto::CreateFileWithContentRequestDto) -> ();
}

service_command! {
    [async result] save_editable_file(request: fm_transport_dto::SaveEditableFileRequestDto) -> fm_transport_dto::SaveEditableFileResponseDto;
}

service_command! {
/// Searches a file's content through the same application service as Axum,
/// for the in-app large file viewer (task 0088).
    [async result] search_in_file(request: SearchInFileRequestDto) -> SearchInFileResponseDto;
}

service_command! {
/// Recursively sums a directory's total size through the same application service as Axum
/// (task 0071's Total Commander-style folder-size key).
    [async result] calculate_folder_size(request: CalculateFolderSizeRequestDto) -> CalculateFolderSizeResponseDto;
}

service_command! {
/// Checks a batch rename before it runs (task 0524).
    [async result] validate_rename_batch(request: ValidateRenameBatchRequestDto) -> ValidateRenameBatchResponseDto;
}

service_command! {
/// Keeps a finished disk-usage scan (task 0516).
    [async result] save_disk_usage_scan(request: SaveDiskUsageScanRequestDto) -> SavedDiskUsageScanDto;
}

service_command! {
/// Lists the scans saved for a folder (task 0516).
    [async result] list_saved_disk_usage_scans(request: ListSavedDiskUsageScansRequestDto) -> ListSavedDiskUsageScansResponseDto;
}

service_command! {
/// Removes a saved disk-usage scan (task 0516).
    [async result] delete_saved_disk_usage_scan(request: DeleteSavedDiskUsageScanRequestDto) -> ();
}

service_command! {
/// Compares a finished scan with a saved one (task 0516).
    [async result] compare_disk_usage_scan(request: CompareDiskUsageScanRequestDto) -> CompareDiskUsageScanResponseDto;
}

service_command! {
/// Lists the earlier copies of a file kept in storage snapshots (task 0534).
    [async result] previous_versions(request: PreviousVersionsRequestDto) -> PreviousVersionsResponseDto;
}

service_command! {
/// Creates a share link for a file or folder on a storage service, identical in shape to
/// `POST /api/v1/files/share-link` (task 0507).
    [async result] create_share_link(request: CreateShareLinkRequestDto) -> ShareLinkDto;
}

service_command! {
/// Makes a cloud version of a file its content again, identical in shape to
/// `POST /api/v1/files/previous-versions/restore` (task 0507).
    [async result] restore_previous_version(request: PreviousVersionTargetDto) -> ();
}

service_command! {
/// Saves a cloud version of a file as a new file beside it, identical in shape to
/// `POST /api/v1/files/previous-versions/save-copy` (task 0507).
    [async result] save_previous_version_copy(request: PreviousVersionTargetDto) -> SavedVersionCopyDto;
}

service_command! {
/// Downloads a service's version of a file for viewing, identical in shape to
/// `POST /api/v1/files/previous-versions/open` (task 0534).
    [async result] open_previous_version(request: PreviousVersionTargetDto) -> EntrySummaryDto;
}

service_command! {
/// Computes an archive summary through the same application service as Axum.
    [async result] archive_summary(request: ArchiveSummaryRequestDto) -> ArchiveSummaryResponseDto;
}

/// Starts a hierarchical disk-usage scan. Results and terminal failures arrive over the shared
/// event stream, so the IPC request does not remain open for the lifetime of a large scan.
fn dispatch_disk_usage_scan(
    service: Arc<fm_application::FileManagerService>,
    request: ScanDiskUsageRequestDto,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        service.run_disk_usage_job(request).await;
    })
}

#[tauri::command]
pub(crate) fn scan_disk_usage(state: State<'_, AppState>, request: ScanDiskUsageRequestDto) {
    std::mem::drop(dispatch_disk_usage_scan(
        Arc::clone(&state.service),
        request,
    ));
}

/// Cancels a running disk-usage scan (task 0118 follow-up) through the shared service, for
/// aborting/closing a scan's tab so the blocking traversal actually stops.
#[tauri::command]
pub(crate) fn cancel_disk_usage(
    state: State<'_, AppState>,
    scan_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_disk_usage(scan_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Scans a `.app` bundle's well-known related-file locations through the same application
/// service as Axum, for the uninstall review checklist (task 0148). Read-only: nothing is
/// deleted by this call.
#[tauri::command]
pub(crate) async fn discover_application_uninstall_candidates(
    state: State<'_, AppState>,
    request: DiscoverApplicationUninstallCandidatesRequestDto,
) -> Result<DiscoverApplicationUninstallCandidatesResponseDto, ApplicationErrorDto> {
    state
        .service
        .discover_application_uninstall_candidates(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Removes a `.app` bundle's pinned Dock icon through the same application service as Axum, once
/// the user confirms an uninstall (task 0148 follow-up). Best-effort: no pinned icon is a normal
/// `removed: false`, not an error.
#[tauri::command]
pub(crate) async fn remove_application_dock_icon(
    state: State<'_, AppState>,
    request: RemoveApplicationDockIconRequestDto,
) -> Result<RemoveApplicationDockIconResponseDto, ApplicationErrorDto> {
    state
        .service
        .remove_application_dock_icon(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Fetches a file's git commit history through the same application service as Axum, for the
/// Alt+Space metadata panel's history section (task 0135).
#[tauri::command]
pub(crate) async fn get_file_git_history(
    state: State<'_, AppState>,
    request: GetFileGitHistoryRequestDto,
) -> Result<GetFileGitHistoryResponseDto, ApplicationErrorDto> {
    Ok(state.service.git_file_history(request).await)
}

/// The git state of the working tree that owns a folder (task 0331), through the same
/// application service as Axum.
#[tauri::command]
pub(crate) async fn get_git_repository(
    state: State<'_, AppState>,
    request: GetGitRepositoryRequestDto,
) -> Result<GetGitRepositoryResponseDto, ApplicationErrorDto> {
    Ok(state.service.git_repository(request).await)
}

/// The colour tags among the given entries (task 0330).
#[tauri::command]
pub(crate) async fn get_file_tags(
    state: State<'_, AppState>,
    request: fm_transport_dto::GetFileTagsRequestDto,
) -> Result<fm_transport_dto::GetFileTagsResponseDto, ApplicationErrorDto> {
    state
        .service
        .file_tags(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Adds or removes one colour tag on entries (task 0330).
#[tauri::command]
pub(crate) async fn assign_file_tag(
    state: State<'_, AppState>,
    request: fm_transport_dto::AssignFileTagRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .assign_file_tag(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Every tag colour with its name and entry count (task 0330).
#[tauri::command]
pub(crate) async fn list_file_tags(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::ListFileTagsResponseDto, ApplicationErrorDto> {
    Ok(state.service.list_file_tags())
}

/// Creates a tag (task 0330).
#[tauri::command]
pub(crate) async fn create_file_tag(
    state: State<'_, AppState>,
    request: fm_transport_dto::CreateFileTagRequestDto,
) -> Result<fm_transport_dto::FileTagDto, ApplicationErrorDto> {
    state
        .service
        .create_file_tag(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Renames and/or recolours a tag (task 0330).
#[tauri::command]
pub(crate) async fn update_file_tag(
    state: State<'_, AppState>,
    request: fm_transport_dto::UpdateFileTagRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .update_file_tag(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes a tag and takes it off every entry (task 0330).
#[tauri::command]
pub(crate) async fn delete_file_tag(
    state: State<'_, AppState>,
    request: fm_transport_dto::DeleteFileTagRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_file_tag(&request.id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Switches a working tree to a local branch (task 0331).
    [async result] switch_git_branch(request: SwitchGitBranchRequestDto) -> SwitchGitBranchResponseDto;
}

service_command! {
/// The two sides of a git comparison of one file (task 0526).
    [async result] get_git_file_diff(request: fm_transport_dto::GitFileDiffRequestDto) -> fm_transport_dto::GitFileDiffResponseDto = git_file_diff(request);
}

service_command! {
/// Stages or unstages entries (task 0526).
    [async result] stage_git_files(request: fm_transport_dto::GitStageRequestDto) -> () = git_stage(request);
}

service_command! {
/// Restores a file from `HEAD`, keeping its content in the trash (task 0526).
    [async result] discard_git_changes(request: fm_transport_dto::GitDiscardRequestDto) -> () = git_discard(request);
}

service_command! {
/// What the next commit would contain (task 0526).
    [async result] get_git_staged_changes(request: fm_transport_dto::GitStagedRequestDto) -> fm_transport_dto::GitStagedResponseDto = git_staged(request);
}

/// A fresh, unique window label for a new window on `workspace_id` (task 0143 sub-task (b)).
/// Every call returns a different label - "Open in New Window" is meant to always open another
/// window, even for a workspace that already has one or more windows open, so labels can't be
/// reused as a dedup key the way an earlier version of this command did. The `workspace-<id>`
/// prefix is still what the capability glob (`capabilities/default.json`) and
/// [`canonical_workspace_window_label`] key off of; the `_<nonce>` suffix only exists to keep
/// labels distinct.
fn workspace_window_label(workspace_id: Uuid) -> String {
    format!("workspace-{workspace_id}_{}", Uuid::new_v4())
}

/// Reduces a window label back to its stable `workspace-<id>` form, stripping the uniquifying
/// nonce `workspace_window_label` appends. Passed to `tauri-plugin-window-state`'s `map_label` so
/// every window opened for the same workspace shares one remembered frame (position/size) instead
/// of each getting its own, now that windows for a workspace are no longer deduplicated by label.
/// Labels with no nonce (`"main"`) pass through unchanged.
pub(crate) fn canonical_workspace_window_label(label: &str) -> &str {
    label.split('_').next().unwrap_or(label)
}

/// The inverse of `workspace_window_label`: recovers the workspace id a window was opened for
/// from its label, or `None` for the config-declared `"main"` window (which carries no id in its
/// label) or any other non-`workspace-<id>` label. Used on window close to find the ephemeral
/// workspace (if any) that window's close should delete (ephemeral per-window workspaces spec
/// follow-up).
pub(crate) fn workspace_id_from_label(label: &str) -> Option<Uuid> {
    canonical_workspace_window_label(label)
        .strip_prefix("workspace-")
        .and_then(|id| Uuid::parse_str(id).ok())
}

/// Picks out the workspaces `lib.rs`'s `setup()` should restore a window for at startup - every
/// `ephemeral` (per-window) workspace still on disk, meaning it survived a previous app *quit*
/// rather than the user closing that window (which deletes its own ephemeral workspace - see
/// `QuittingFlag` in `lib.rs`). Named/template workspaces are never restored as their own window;
/// they only ever become a window's *source* via `open_workspace_window`'s fork
/// (ephemeral per-window workspaces spec follow-up, phase 2).
pub(crate) fn ephemeral_workspace_ids(summaries: &[WorkspaceSummaryDto]) -> Vec<Uuid> {
    summaries
        .iter()
        .filter(|summary| summary.ephemeral)
        .map(|summary| summary.id)
        .collect()
}

/// The app's single declared window entry from `tauri.conf.json`, used as a template for every
/// window this host builds - its `"create": false` there stops Tauri auto-building it at
/// startup, so `lib.rs`'s `setup()` and this module build every window explicitly instead
/// (ephemeral per-window workspaces spec follow-up, phase 2). Panics if the config declares no
/// window at all, which would mean `tauri.conf.json` itself is broken.
fn declared_window_config<R: Runtime>(app: &AppHandle<R>) -> WindowConfig {
    app.config()
        .app
        .windows
        .first()
        .cloned()
        .expect("tauri.conf.json must declare at least one window")
}

/// Builds and shows the app's single default window ("main"), using the declared config as-is -
/// the app's normal cold-start path when there is no surviving ephemeral workspace to restore.
/// Its frontend calls `start_workspace(None)`, resolving the last-active named workspace or
/// creating a default one (spec §5.3.7).
pub(crate) fn build_default_window<R: Runtime>(
    app: &AppHandle<R>,
) -> tauri::Result<tauri::WebviewWindow<R>> {
    tauri::WebviewWindowBuilder::from_config(app, &declared_window_config(app))?.build()
}

/// Builds and shows a new OS window on `workspace_id`, reusing the declared window's config
/// (title, size, macOS title-bar style, etc.) but with its own label and a
/// `?workspaceId=<id>` URL, so its frontend calls `start_workspace` with that id explicitly on
/// boot instead of falling back to the last-active workspace (spec §5.3.7; see
/// `frontend/src/app/app-shell.ts`'s startup path). Shared by [`open_workspace_window`] (after
/// forking a brand-new ephemeral workspace) and `lib.rs`'s startup restore of ephemeral
/// workspaces that survived a previous quit (ephemeral per-window workspaces spec follow-up,
/// phase 2) - callers differ only in whether `workspace_id` was just created or already existed.
pub(crate) fn build_workspace_window<R: Runtime>(
    app: &AppHandle<R>,
    workspace_id: Uuid,
) -> tauri::Result<tauri::WebviewWindow<R>> {
    let mut config = declared_window_config(app);
    config.label = workspace_window_label(workspace_id);
    config.url = tauri::WebviewUrl::App(format!("index.html?workspaceId={workspace_id}").into());
    let window = tauri::WebviewWindowBuilder::from_config(app, &config)?.build()?;
    // Recorded now so a launch can be opened in it before its frontend has started.
    if let Some(session) = app.try_state::<crate::window_session::WindowSession>() {
        session.record(window.label(), workspace_id);
    }
    Ok(window)
}

/// Opens one window per surviving ephemeral workspace, or a single default window if none
/// survived - the app's cold-start restore logic (`lib.rs`'s `setup()`), factored out so it can
/// also run when macOS reactivates the app with no visible windows open (`RunEvent::Reopen`).
///
/// Without this second call site, closing the app's last window (the ordinary macOS red-button
/// close, which does not quit the app - see `QuittingFlag`'s doc comment) left the process
/// running with zero windows and no way to bring one back: `tauri_plugin_single_instance`'s
/// callback only fires for a genuine new OS-level launch, not for the Dock icon reactivating an
/// already-running app, and nothing handled `RunEvent::Reopen` to create a window in that case
/// either. From the user's perspective this looked exactly like "quit and reopen lost my
/// workspace" - clicking the Dock icon silently did nothing, so recovering meant force-quitting
/// and relaunching a truly fresh process, by which point the ephemeral workspace behind the
/// closed window had already been deleted (correctly, per that window's own close).
pub(crate) async fn open_startup_windows<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let service = app.state::<AppState>().service.clone();
    let summaries = service.list_workspaces().await.unwrap_or_default();
    // Prefer the workspace each window was actually showing when the app last ran (named or
    // ephemeral); fall back to surviving ephemeral workspaces for sessions saved before windows
    // were tracked.
    let saved_ids: Vec<Uuid> = app
        .state::<crate::window_session::WindowSession>()
        .take_saved()
        .into_iter()
        .filter(|id| summaries.iter().any(|summary| summary.id == *id))
        .collect();
    let surviving_ephemeral_ids = if saved_ids.is_empty() {
        ephemeral_workspace_ids(&summaries)
    } else {
        saved_ids
    };

    if surviving_ephemeral_ids.is_empty() {
        let _window = build_default_window(app)?;
        #[cfg(target_os = "windows")]
        let _ = _window.set_decorations(false);
    } else {
        for workspace_id in surviving_ephemeral_ids {
            let _window = build_workspace_window(app, workspace_id)?;
            #[cfg(target_os = "windows")]
            let _ = _window.set_decorations(false);
        }
    }
    Ok(())
}

/// Opens a new OS window on its own private, disposable ("ephemeral") workspace forked from
/// `source_workspace_id`'s current shape - or the hardcoded default shape if `None`, when there
/// is no named workspace to fork from yet (ephemeral per-window workspaces spec follow-up).
/// Windows are never made to share a live workspace id any more: each fork gets its own id, so
/// the existing per-id revision/event isolation keeps two windows from stomping each other's
/// tabs/panes/focus, with no cross-window merge logic required anywhere.
///
/// Deliberately does not reuse the `AppState`-managed `FileManagerService` through any
/// window-specific state: every window shares the same `Arc` already `.manage()`d once in
/// `run()`, so no new service wiring is needed here - only window lifecycle.
#[tauri::command]
pub(crate) async fn open_workspace_window(
    app: AppHandle,
    source_workspace_id: Option<Uuid>,
) -> Result<(), String> {
    open_forked_window(&app, source_workspace_id).await
}

/// Forks a private workspace from `source_workspace_id` and shows it in a new window.
pub(crate) async fn open_forked_window<R: Runtime>(
    app: &AppHandle<R>,
    source_workspace_id: Option<Uuid>,
) -> Result<(), String> {
    let forked = app
        .state::<AppState>()
        .service
        .fork_workspace(source_workspace_id)
        .await
        .map_err(|error| error.to_string())?;
    build_workspace_window(app, forked.id).map_err(|error| error.to_string())?;
    Ok(())
}

/// Whether the app has a visible workspace window on the Space the user is looking at.
#[cfg(target_os = "macos")]
pub(crate) fn has_workspace_window_on_active_space<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.webview_windows().into_iter().any(|(label, window)| {
        crate::window_session::is_workspace_window(&label)
            && window.is_visible().unwrap_or(false)
            && window
                .ns_window()
                .ok()
                .and_then(std::ptr::NonNull::new)
                .is_some_and(fm_platform_macos::spaces::window_is_on_active_space)
    })
}

/// Warm start on another desktop: macOS reactivated the running app (Dock icon, Spotlight, `open
/// -a`) but none of its windows is on the Space the user is looking at - which happens when the
/// system setting "When switching to an application, switch to a Space with open windows for the
/// application" is off. Opens a window right here, forked from the most recently opened window's
/// workspace (or the default shape when none is tracked). Returns `true` when a window was opened.
///
/// A window is never *moved* between Spaces and the Space of an existing window is never
/// changed: macOS offers no public API for either (see task 0143), so this only adds a window
/// where the user is.
#[cfg(target_os = "macos")]
pub(crate) async fn open_window_on_active_space_if_none<R: Runtime>(app: &AppHandle<R>) -> bool {
    if has_workspace_window_on_active_space(app) {
        return false;
    }
    let source = app
        .state::<crate::window_session::WindowSession>()
        .latest()
        .map(|(_, workspace_id)| workspace_id);
    match open_forked_window(app, source).await {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "could not open a window on the active desktop");
            false
        }
    }
}

/// Label prefix of F3 viewer windows (`viewer-<uuid>`).
pub(crate) const VIEWER_WINDOW_PREFIX: &str = "viewer-";
/// Largest accepted viewer request payload, far above any real entry summary.
const VIEWER_PAYLOAD_MAX_BYTES: usize = 8 * 1024;
const VIEWER_TITLE_MAX_CHARS: usize = 200;

/// A viewer request is a base64url-encoded entry description built by the frontend. Only that
/// alphabet is allowed so the payload can be placed in the app URL's query without any escaping
/// or URL-injection concerns.
fn validate_viewer_payload(payload: &str) -> Result<(), CommandFailure> {
    if payload.is_empty() || payload.len() > VIEWER_PAYLOAD_MAX_BYTES {
        return Err(CommandFailure::new(
            "invalidViewerRequest",
            "invalid viewer request size",
        ));
    }
    if !payload
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(CommandFailure::new(
            "invalidViewerRequest",
            "invalid viewer request encoding",
        ));
    }
    Ok(())
}

/// Opens the Lister-style viewer for one file in its own OS window (the "open viewer in a
/// separate window" setting). The window loads the same frontend bundle with a `?viewer=` query,
/// which makes it mount only the viewer instead of the full app shell, and shares the host's
/// single `FileManagerService` like every other window.
#[tauri::command]
pub(crate) async fn open_viewer_window(
    app: AppHandle,
    payload: String,
    title: String,
) -> Result<(), CommandFailure> {
    validate_viewer_payload(&payload)?;
    let title: String = title.chars().take(VIEWER_TITLE_MAX_CHARS).collect();
    tauri::WebviewWindowBuilder::new(
        &app,
        format!("{VIEWER_WINDOW_PREFIX}{}", Uuid::new_v4()),
        tauri::WebviewUrl::App(format!("index.html?viewer={payload}").into()),
    )
    .title(title)
    .inner_size(1000.0, 720.0)
    .min_inner_size(480.0, 320.0)
    .zoom_hotkeys_enabled(true)
    .build()
    .map_err(CommandFailure::platform)?;
    Ok(())
}

service_command! {
/// Writes an ephemeral (per-window) workspace's current tabs/panes/layout back into
/// `target_workspace_id`, or - if omitted - the named workspace it was forked from, creating
/// one if it was seeded from the hardcoded default and has no source yet - identical in effect
/// to `WorkspaceService::resync` (ephemeral per-window workspaces spec follow-up). Returns the
/// target named workspace, not the ephemeral one.
    [async result] resync_workspace(workspace_id: Uuid, target_workspace_id: Option<Uuid>) -> WorkspaceDto;
}

service_command! {
/// Lists every stored workspace as a lightweight summary, identical in shape
/// to `GET /api/v1/workspaces`.
    [async result] list_workspaces() -> Vec<WorkspaceSummaryDto>;
}

/// Runs the workspace startup lifecycle, identical in shape to
/// `POST /api/v1/workspaces/start`: opens `workspace_id` if given, otherwise
/// the last-active workspace, otherwise creates a default.
#[tauri::command]
pub(crate) async fn start_workspace<R: Runtime>(
    window: Window<R>,
    state: State<'_, AppState>,
    session: State<'_, crate::window_session::WindowSession>,
    workspace_id: Option<Uuid>,
) -> Result<WorkspaceDto, ApplicationErrorDto> {
    let workspace = state
        .service
        .start_workspace(workspace_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))?;
    record_window_workspace(&window, &session, workspace.id);
    Ok(workspace)
}

/// The system hooks this installation can switch on (task 0540).
#[tauri::command]
pub(crate) async fn shell_integrations()
-> Result<Vec<crate::shell_integration::IntegrationStatus>, CommandFailure> {
    on_blocking_thread(|host| Ok(host.statuses())).await
}

/// Switches one hook on or off; returns the resulting state of all of them.
#[tauri::command]
pub(crate) async fn set_shell_integration(
    integration: crate::shell_integration::Integration,
    enabled: bool,
) -> Result<Vec<crate::shell_integration::IntegrationStatus>, CommandFailure> {
    on_blocking_thread(move |host| {
        host.apply(integration, enabled)
            .map_err(CommandFailure::platform)?;
        Ok(host.statuses())
    })
    .await
}

/// Registry queries, system prompts and file writes stay off the UI thread.
async fn on_blocking_thread<T: Send + 'static>(
    work: impl FnOnce(&crate::shell_integration::Host) -> Result<T, CommandFailure> + Send + 'static,
) -> Result<T, CommandFailure> {
    tauri::async_runtime::spawn_blocking(move || match crate::shell_integration::Host::current() {
        Some(host) => work(&host),
        None => Err(CommandFailure::platform("no home directory")),
    })
    .await
    .map_err(CommandFailure::platform)?
}

/// The entries a launch asked this workspace's window to put the cursor on (task 0540), once.
#[tauri::command]
pub(crate) fn take_launch_reveals(
    reveals: State<'_, crate::launch::PendingReveals>,
    workspace_id: Uuid,
) -> Vec<crate::launch::LaunchReveal> {
    reveals.take(workspace_id)
}

/// Remembers which workspace `window` shows so the next launch restores it there.
fn record_window_workspace<R: Runtime>(
    window: &Window<R>,
    session: &crate::window_session::WindowSession,
    workspace_id: Uuid,
) {
    if crate::window_session::is_workspace_window(window.label()) {
        session.record(window.label(), workspace_id);
    }
}

service_command! {
/// Creates and persists a new workspace, identical in shape to
/// `POST /api/v1/workspaces`.
    [async result] create_workspace(request: CreateWorkspaceRequestDto) -> WorkspaceDto = create_workspace(request.name);
}

service_command! {
/// Loads a single workspace by id, identical in shape to
/// `GET /api/v1/workspaces/{workspaceId}`.
    [async result] get_workspace(workspace_id: Uuid) -> WorkspaceDto;
}

service_command! {
/// Deletes a workspace, identical in shape to
/// `DELETE /api/v1/workspaces/{workspaceId}`.
    [async result] delete_workspace(workspace_id: Uuid, expected_revision: Option<u64>) -> ();
}

/// Selects an existing workspace as the last-active workspace, identical in
/// shape to `POST /api/v1/workspaces/{workspaceId}/open`.
#[tauri::command]
pub(crate) async fn open_workspace<R: Runtime>(
    window: Window<R>,
    state: State<'_, AppState>,
    session: State<'_, crate::window_session::WindowSession>,
    workspace_id: Uuid,
) -> Result<WorkspaceDto, ApplicationErrorDto> {
    let workspace = state
        .service
        .open_workspace(workspace_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))?;
    record_window_workspace(&window, &session, workspace.id);
    Ok(workspace)
}

service_command! {
/// Applies a workspace command, identical in shape to
/// `POST /api/v1/workspaces/{workspaceId}/commands`.
    [async result] apply_workspace_command(command: WorkspaceCommandDto) -> WorkspaceDto;
}

/// Starts an operation through the same service method as REST.
///
/// Must be `async` (not a plain blocking command): `Scheduler::submit` calls
/// `tokio::spawn` internally, which panics without a live Tokio reactor.
/// Tauri only guarantees that context for `async fn` commands.
#[tauri::command]
pub(crate) async fn start_operation(
    state: State<'_, AppState>,
    request: StartOperationRequestDto,
    idempotency_key: Option<String>,
) -> Result<OperationDto, ApplicationErrorDto> {
    state
        .service
        .start_operation(request, idempotency_key)
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
service_command! {
/// Resolves a symbolic link to its target, same as `POST /api/v1/link-target`.
    [async result] resolve_link_target(request: fm_transport_dto::ResolveLinkTargetRequestDto) -> fm_transport_dto::EntrySummaryDto;
}
service_command! {
/// Lists a planned transfer's sources that already exist in the destination, same as
/// `POST /api/v1/operations/transfer-conflicts` (task 0062).
    [async result] find_transfer_conflicts(request: fm_transport_dto::TransferConflictsRequestDto) -> fm_transport_dto::TransferConflictsDto = transfer_conflicts(request);
}
service_command! {
/// Lists link kinds for a target/destination pair, same as `POST /api/v1/link-options` (task 0168).
    [async result] get_link_options(request: LinkOptionsRequestDto) -> LinkOptionsDto = link_options(request);
}
/// Lists interrupted transfers, same as `GET /api/v1/operations/interrupted` (task 0300).
#[tauri::command]
pub(crate) async fn list_interrupted_transfers(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::InterruptedTransfersDto, ApplicationErrorDto> {
    Ok(state.service.list_interrupted_transfers().await)
}
service_command! {
/// Restarts an interrupted transfer, same as `POST /api/v1/operations/interrupted/{id}/restart`.
    [async result] restart_interrupted_transfer(operation_id: String, resume: Option<bool>) -> OperationDto = restart_interrupted_transfer(&operation_id, resume.unwrap_or(false));
}
service_command! {
/// Discards an interrupted transfer, same as `POST /api/v1/operations/interrupted/{id}/discard`.
    [async result] discard_interrupted_transfer(operation_id: String) -> () = discard_interrupted_transfer(&operation_id);
}
service_command! {
/// Lists operation snapshots through the shared service.
    [sync plain] list_operations() -> Vec<OperationDto>;
}
service_command! {
/// Gets one operation through the shared service.
    [sync result] get_operation(operation_id: Uuid) -> OperationDto = get_operation(OperationId::from(operation_id));
}
service_command! {
    /// Applies an operation lifecycle command through the shared service.
    [sync result] cancel_operation(operation_id: Uuid) -> () = cancel_operation(OperationId::from(operation_id));
}
service_command! {
    /// Applies an operation lifecycle command through the shared service.
    [sync result] pause_operation(operation_id: Uuid) -> () = pause_operation(OperationId::from(operation_id));
}
service_command! {
    /// Applies an operation lifecycle command through the shared service.
    [sync result] resume_operation(operation_id: Uuid) -> () = resume_operation(OperationId::from(operation_id));
}
/// Starts an undo job through the same service method as REST.
#[tauri::command]
pub(crate) async fn undo_operation(
    state: State<'_, AppState>,
    operation_id: Uuid,
) -> Result<OperationDto, ApplicationErrorDto> {
    state
        .service
        .undo_operation(OperationId::from(operation_id))
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}
service_command! {
/// Resolves a pending operation conflict through the shared service.
    [sync result] resolve_operation_conflict(operation_id: Uuid, request: ResolveOperationConflictRequestDto) -> () = resolve_operation_conflict(OperationId::from(operation_id), request);
}

service_command! {
/// Lists the registered actions through the same service method as REST.
    [sync plain] list_actions() -> Vec<ActionDescriptorDto>;
}

/// Invokes a registered action through the same service method as REST.
///
/// Must be `async`: mutating actions delegate to `start_operation`, which
/// calls `Scheduler::submit` (`tokio::spawn`) and panics without a live
/// Tokio reactor outside an `async fn` command.
#[tauri::command]
pub(crate) async fn invoke_action<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    action_id: String,
    request: InvokeActionRequestDto,
    idempotency_key: Option<String>,
) -> Result<ActionResultDto, ApplicationErrorDto> {
    if action_id == "core.quickLook" {
        let service = Arc::clone(&state.service);
        let (sender, receiver) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let result = service.invoke_action(action_id, request, idempotency_key);
            let _ = sender.send(result);
        })
        .map_err(|_| fm_application::ApplicationError::Internal.into_dto(Uuid::new_v4()))?;
        return receiver
            .await
            .map_err(|_| fm_application::ApplicationError::Internal.into_dto(Uuid::new_v4()))?
            .map_err(|error| error.into_dto(Uuid::new_v4()));
    }
    state
        .service
        .invoke_action(action_id, request, idempotency_key)
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}

service_command! {
/// Lists "New file from template" entries across app, folder and plugin sources (task 0312).
    [sync plain] list_file_templates() -> Vec<fm_transport_dto::FileTemplateEntryDto>;
}

/// Streams the next file-assistant reply through a saved LLM profile (task 0321): fragments, then
/// one final event on `events`. Every outcome arrives as an event, so the command itself succeeds.
#[tauri::command]
pub(crate) async fn stream_file_assistant_reply(
    state: State<'_, AppState>,
    request: fm_transport_dto::FileAssistantRequestDto,
    events: Channel<fm_transport_dto::FileAssistantEventDto>,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .stream_file_assistant_reply(request, &mut |event| {
            // A closed channel means the window is gone; there is no one left to tell.
            let _ = events.send(event);
        })
        .await;
    Ok(())
}

/// Cancels one running file-assistant reply.
#[tauri::command]
pub(crate) fn cancel_file_assistant_reply(
    state: State<'_, AppState>,
    request: fm_transport_dto::CancelFileAssistantRequestDto,
) {
    state.service.cancel_file_assistant_reply(request);
}

/// Lists a workspace's saved chat conversations (task 0324).
#[tauri::command]
pub(crate) fn list_chat_conversations(
    state: State<'_, AppState>,
    workspace_id: Uuid,
) -> Result<Vec<fm_transport_dto::ChatConversationSummaryDto>, ApplicationErrorDto> {
    state
        .service
        .list_chat_conversations(workspace_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Starts an empty chat conversation in a workspace.
    [sync result] create_chat_conversation(workspace_id: Uuid) -> fm_transport_dto::ChatConversationDto;
}

service_command! {
/// Loads one chat conversation with its messages.
    [sync result] get_chat_conversation(workspace_id: Uuid, conversation_id: Uuid) -> fm_transport_dto::ChatConversationDto;
}

service_command! {
/// Renames a chat conversation.
    [sync result] rename_chat_conversation(workspace_id: Uuid, conversation_id: Uuid, request: fm_transport_dto::RenameChatConversationRequestDto) -> fm_transport_dto::ChatConversationDto;
}

service_command! {
/// Starts a new chat conversation with the first messages of another (task 0359).
    [sync result] fork_chat_conversation(workspace_id: Uuid, conversation_id: Uuid, request: fm_transport_dto::ForkChatConversationRequestDto) -> fm_transport_dto::ChatConversationDto;
}

/// The paths under a chat's folder, for `@` completion (task 0377).
#[tauri::command]
pub(crate) async fn chat_files(
    state: State<'_, AppState>,
    folder: String,
) -> Result<fm_transport_dto::TerminalAssistFilesDto, ()> {
    Ok(state.service.chat_files(&folder).await)
}

/// The skills a chat in a folder can invoke with `/name` (task 0377).
#[tauri::command]
pub(crate) async fn chat_skills(
    state: State<'_, AppState>,
    folder: Option<String>,
) -> Result<Vec<fm_transport_dto::ChatSkillDto>, ()> {
    Ok(state
        .service
        .chat_skills(&desktop_semantic_access(), folder.as_deref())
        .await)
}

service_command! {
/// Drops the messages of a chat conversation from a point on, in place ("rewind").
    [sync result] rewind_chat_conversation(workspace_id: Uuid, conversation_id: Uuid, request: fm_transport_dto::RewindChatConversationRequestDto) -> fm_transport_dto::ChatConversationDto;
}

service_command! {
/// Lists the turns of a chat conversation or terminal session that changed files (task 0397).
    [sync plain] list_agent_checkpoints(key: String) -> Vec<fm_transport_dto::AgentCheckpointDto> = list_agent_checkpoints(&key);
}

service_command! {
/// Ranks the agent's tools by how often their calls fail, are repaired or repeat (task 0408).
    [sync plain] get_agent_friction() -> fm_transport_dto::AgentFrictionReportDto = agent_friction_report();
}

service_command! {
/// Lists the lessons the assistants learned (task 0410).
    [async result] list_agent_lessons() -> fm_transport_dto::AgentLessonsDto = agent_lessons();
}

service_command! {
/// "Remember this": an active lesson in the person's own words (task 0410).
    [async result] remember_agent_lesson(request: fm_transport_dto::RememberAgentLessonRequestDto) -> fm_transport_dto::AgentLessonDto;
}

service_command! {
/// Activates or retires one lesson (task 0410).
    [async result] set_agent_lesson_status(id: String, request: fm_transport_dto::SetAgentLessonStatusRequestDto) -> fm_transport_dto::AgentLessonDto = set_agent_lesson_status(&id, request);
}

service_command! {
/// Deletes one lesson's note (task 0410).
    [async result] delete_agent_lesson(id: String) -> () = delete_agent_lesson(&id);
}

service_command! {
/// Puts back the files an agent changed, from a turn on (task 0397).
    [async result] rewind_agent_files(request: fm_transport_dto::RewindAgentFilesRequestDto) -> fm_transport_dto::AgentRewindReportDto;
}

service_command! {
/// Deletes a chat conversation and everything saved in it.
    [sync result] delete_chat_conversation(workspace_id: Uuid, conversation_id: Uuid) -> ();
}

service_command! {
/// Answers one terminal assistance question (task 0333, phase 1). The result is text; the command
/// it may contain is only inserted at the prompt by the person, never run.
    [async plain] terminal_assist(request: fm_transport_dto::TerminalAssistRequestDto) -> Result<fm_transport_dto::TerminalAssistReplyDto, fm_transport_dto::ChatFailureDto> = terminal_assist(&desktop_semantic_access(), with_local_shell(request));
}

/// A local folder's assistant request names the shell its terminal starts (task 0333), since the
/// terminal knows it and the request does not carry it. A remote shell stays `unknown`.
fn with_local_shell(
    mut request: fm_transport_dto::TerminalAssistRequestDto,
) -> fm_transport_dto::TerminalAssistRequestDto {
    if request.shell.is_none() && request.working_directory.starts_with("file:") {
        request.shell = Some(fm_terminal::default_shell_name());
    }
    request
}

/// Like `terminal_assist`, and the finished lines of the answer and the steps are sent on `events`
/// while the model is still writing (task 0336).
#[tauri::command]
pub(crate) async fn terminal_assist_stream(
    state: State<'_, AppState>,
    request: fm_transport_dto::TerminalAssistRequestDto,
    events: Channel<fm_transport_dto::TerminalAssistEventDto>,
) -> Result<fm_transport_dto::TerminalAssistReplyDto, fm_transport_dto::ChatFailureDto> {
    state
        .service
        .terminal_assist_streaming(
            &desktop_semantic_access(),
            with_local_shell(request),
            &mut |event| {
                // A closed channel means the window is gone; there is no one left to tell.
                let _ = events.send(event);
            },
        )
        .await
}

/// The local shell's own command history, oldest first, for suggestions in a local terminal
/// (task 0333). Read here and never sent anywhere.
#[tauri::command]
pub(crate) fn terminal_shell_history() -> Vec<String> {
    crate::shell_history::read_history(&fm_terminal::default_shell_name())
}

/// Forgets a terminal tab's assistant session when the tab closes (task 0336).
#[tauri::command]
pub(crate) async fn terminal_assist_close(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), ApplicationErrorDto> {
    // Async so the background summary of a session record (task 0358) has a runtime to run on;
    // the session itself is closed at once.
    state.service.terminal_assist_close(&session_id);
    Ok(())
}

/// What a command the assistant asks to run does, described without the conversation (0364).
#[tauri::command]
pub(crate) async fn terminal_assist_describe_command(
    state: State<'_, AppState>,
    command: String,
    working_directory: String,
) -> Result<Option<String>, ()> {
    Ok(state
        .service
        .terminal_assist_describe_command(&command, &working_directory)
        .await)
}

service_command! {
/// Deletes a saved terminal assistant session (task 0359).
    [sync plain] terminal_assist_delete_saved(saved_id: String) -> bool = terminal_assist_delete_saved(&saved_id);
}

service_command! {
/// The questions of a terminal tab's assistant session, oldest first (task 0359).
    [sync plain] terminal_assist_questions(session_id: String) -> Vec<String> = terminal_assist_questions(&session_id);
}

service_command! {
/// Starts a tab session with the history before one question of another (task 0359).
    [sync plain] terminal_assist_fork(session_id: String, question: u32, into: String) -> Option<String> = terminal_assist_fork(&session_id, question, &into);
}

service_command! {
/// The saved terminal assistant sessions, most recent first (task 0354).
    [sync plain] terminal_assist_saved_sessions() -> Vec<fm_transport_dto::TerminalSavedSessionDto>;
}

service_command! {
/// Continues a saved session in a tab's assistant session (task 0354).
    [sync plain] terminal_assist_resume(saved_id: String, session_id: String) -> Option<fm_transport_dto::TerminalSavedSessionDto> = terminal_assist_resume(&saved_id, &session_id);
}

service_command! {
/// Gives a terminal tab's running assistant request a message sent meanwhile (task 0355).
    [sync plain] terminal_assist_steer(session_id: String, text: String) -> bool = terminal_assist_steer(&session_id, &text);
}

service_command! {
/// Takes back a message sent to a terminal tab's running assistant request, before it was read
/// (task 0355).
    [sync plain] terminal_assist_withdraw(session_id: String, text: String) -> bool = terminal_assist_withdraw(&session_id, &text);
}

/// Stops a terminal tab's running assistant request (task 0336).
#[tauri::command]
pub(crate) fn terminal_assist_cancel(state: State<'_, AppState>, session_id: String) {
    state.service.terminal_assist_cancel(&session_id);
}

/// The files under a terminal session's root, for `@` completion (task 0343).
#[tauri::command]
pub(crate) async fn terminal_assist_files(
    state: State<'_, AppState>,
    root: String,
) -> Result<fm_transport_dto::TerminalAssistFilesDto, ()> {
    Ok(state.service.terminal_assist_files(&root).await)
}

/// The skills `/` can invoke in a terminal's folder (task 0343).
#[tauri::command]
pub(crate) async fn terminal_assist_skills(
    state: State<'_, AppState>,
    working_directory: String,
) -> Result<Vec<fm_transport_dto::TerminalAssistSkillDto>, ()> {
    Ok(state
        .service
        .terminal_assist_skills(&desktop_semantic_access(), &working_directory)
        .await)
}

service_command! {
/// Replaces a terminal session's conversation with a summary (`/compact`, task 0343).
    [async plain] terminal_assist_compact(session_id: String) -> Result<(), fm_transport_dto::ChatFailureDto> = terminal_assist_compact(&session_id);
}

/// Where notes live, whether that folder exists, and what setup suggests (task 0337).
#[tauri::command]
pub(crate) async fn get_notes_setup(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::NotesSetupDto, ApplicationErrorDto> {
    Ok(state.service.notes_setup().await)
}

service_command! {
/// Stores an existing folder as the notes folder (task 0337).
    [async result] set_notes_root(request: fm_transport_dto::SetNotesRootRequestDto) -> fm_transport_dto::NotesSetupDto;
}

service_command! {
/// Searches the notes folder, semantically when it is indexed (task 0337).
    [async result] search_notes(request: fm_transport_dto::SearchNotesRequestDto) -> fm_transport_dto::NotesSearchResultDto = search_notes(&desktop_semantic_access(), request);
}

service_command! {
/// Reads one note inside the notes folder (task 0337).
    [async result] read_note(request: fm_transport_dto::ReadNoteRequestDto) -> fm_transport_dto::NoteDto;
}

/// Daily note, quick capture and attachment settings (task 0531).
#[tauri::command]
pub(crate) async fn get_notes_preferences(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::NotesPreferencesDto, ApplicationErrorDto> {
    Ok(state.service.notes_preferences())
}

service_command! {
/// Which notes link to a note (task 0531).
    [async result] get_note_backlinks(request: fm_transport_dto::NoteBacklinksRequestDto) -> fm_transport_dto::NoteBacklinksDto = note_backlinks(request);
}

service_command! {
/// What renaming a note would change (task 0531).
    [async result] preview_note_rename(request: fm_transport_dto::NoteRenameRequestDto) -> fm_transport_dto::NoteRenamePreviewDto;
}

service_command! {
/// Renames a note and its links as one undoable operation (task 0531).
    [async result] rename_note(request: fm_transport_dto::ApplyNoteRenameRequestDto) -> fm_transport_dto::OperationDto;
}

service_command! {
/// Every note in the notes folder (task 0571).
    [async result] list_notes() -> fm_transport_dto::NoteListDto;
}

service_command! {
/// Opens or creates today's note (task 0531).
    [async result] open_daily_note(request: fm_transport_dto::DailyNoteRequestDto) -> fm_transport_dto::NoteTargetDto;
}

service_command! {
/// Appends a captured line to the inbox or today's note (task 0531).
    [async result] capture_note(request: fm_transport_dto::CaptureNoteRequestDto) -> fm_transport_dto::NoteTargetDto;
}

service_command! {
/// Saves an image pasted into a note (task 0531).
    [async result] save_note_attachment(request: fm_transport_dto::SaveNoteAttachmentRequestDto) -> fm_transport_dto::NoteAttachmentDto;
}

service_command! {
/// Drafts a note from a terminal assistant session for review; nothing is written (task 0337).
    [async plain] draft_note(request: fm_transport_dto::DraftNoteRequestDto) -> Result<fm_transport_dto::NoteDraftDto, fm_transport_dto::ChatFailureDto>;
}

/// Streams the next chat reply (task 0324): fragments, then one final event on `events`. Every
/// outcome arrives as an event, so the command itself succeeds.
#[tauri::command]
pub(crate) async fn stream_chat_reply(
    state: State<'_, AppState>,
    request: fm_transport_dto::ChatReplyRequestDto,
    events: Channel<fm_transport_dto::ChatReplyEventDto>,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .stream_chat_reply(&desktop_semantic_access(), request, &mut |event| {
            // A closed channel means the window is gone; there is no one left to tell.
            let _ = events.send(event);
        })
        .await;
    Ok(())
}

/// Stops one running chat reply.
#[tauri::command]
pub(crate) fn cancel_chat_reply(
    state: State<'_, AppState>,
    request: fm_transport_dto::CancelChatReplyRequestDto,
) {
    state.service.cancel_chat_reply(request);
}

/// Gives the person's answer to a file change a chat reply or terminal question waits for (task
/// 0371). Returns whether something was still waiting for it.
#[tauri::command]
pub(crate) fn decide_file_approval(
    state: State<'_, AppState>,
    answer: fm_transport_dto::FileApprovalAnswerDto,
) -> bool {
    state.service.decide_file_approval(answer)
}

service_command! {
/// Generates one bounded batch through the image role (task 0325). Nothing is written to disk: the
/// images are held in the backend's short-lived store until they are saved or discarded.
    [async result] generate_images(request: fm_transport_dto::GenerateImagesRequestDto) -> fm_transport_dto::ImageBatchDto;
}

service_command! {
/// Lists the remembered image prompts, most recently used first.
    [sync result] list_image_prompts() -> Vec<fm_transport_dto::ImagePromptDto>;
}

service_command! {
/// Remembers an image prompt with its settings.
    [sync result] save_image_prompt(prompt: fm_transport_dto::ImagePromptDto) -> fm_transport_dto::ImagePromptDto;
}

service_command! {
/// Forgets one remembered image prompt.
    [sync result] delete_image_prompt(prompt_id: Uuid) -> ();
}

service_command! {
/// The saved window toolbar layout, or `None` while the shipped default applies.
    [sync result] get_toolbar_layout() -> Option<fm_transport_dto::ToolbarLayoutDto>;
}

service_command! {
/// Replaces the saved window toolbar layout.
    [sync result] save_toolbar_layout(layout: fm_transport_dto::ToolbarLayoutDto) -> fm_transport_dto::ToolbarLayoutDto;
}

service_command! {
/// Deletes every cached thumbnail.
    [sync result] clear_thumbnail_cache() -> ();
}

service_command! {
/// Forgets the saved window toolbar layout.
    [sync result] reset_toolbar_layout() -> ();
}

/// Stops one running generation.
#[tauri::command]
pub(crate) fn cancel_image_generation(
    state: State<'_, AppState>,
    request: fm_transport_dto::CancelImageGenerationRequestDto,
) {
    state.service.cancel_image_generation(request);
}

/// The bytes of one stored image: the preview the pane shows, or the original for a save.
#[tauri::command]
pub(crate) fn get_generated_image_bytes(
    state: State<'_, AppState>,
    generation_id: Uuid,
    image_id: Uuid,
    original: bool,
) -> Result<fm_transport_dto::GeneratedImageBytesDto, ApplicationErrorDto> {
    state
        .service
        .generated_image_bytes(generation_id, image_id, original)
        .map(|image| fm_transport_dto::GeneratedImageBytesDto {
            bytes: image.bytes,
            media_type: image.media_type.to_owned(),
        })
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Writes one stored image to the chosen folder and file name. An existing file is refused until the
/// person asks for it to be replaced.
    [async result] save_generated_image(request: fm_transport_dto::SaveGeneratedImageRequestDto) -> fm_transport_dto::SaveGeneratedImageResponseDto;
}

service_command! {
/// How far one running generation has got, as its endpoint reported it. `None` when the endpoint
/// has said nothing about its work.
    [sync plain] get_image_generation_progress(request_id: Uuid) -> Option<fm_transport_dto::ImageGenerationProgressDto> = image_generation_progress(request_id);
}

/// Drops a batch without saving any of its images.
#[tauri::command]
pub(crate) fn discard_image_batch(
    state: State<'_, AppState>,
    request: fm_transport_dto::DiscardImageBatchRequestDto,
) {
    state.service.discard_image_batch(request.generation_id);
}

/// Lists plugins through the shared discovery service.
#[tauri::command]
pub(crate) fn list_plugins(state: State<'_, AppState>) -> Vec<PluginDescriptorDto> {
    state.service.list_plugins()
}

service_command! {
/// Persists plugin enablement through the shared service.
    [sync result] enable_plugin(plugin_id: String) -> () = set_plugin_enabled(plugin_id, true);
}

/// Persists plugin disablement through the shared service.
#[tauri::command]
pub(crate) async fn disable_plugin<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<(), ApplicationErrorDto> {
    crate::plugin_spa::flush_plugin_panels(&app, &plugin_id).await;
    state
        .service
        .set_plugin_enabled(plugin_id.clone(), false)
        .map_err(|error| error.into_dto(Uuid::new_v4()))?;
    crate::plugin_spa::close_plugin_panels(&app, &plugin_id);
    Ok(())
}

service_command! {
/// Returns one plugin's bounded diagnostic log through the shared service.
    [sync result] get_plugin_logs(plugin_id: String) -> Vec<PluginLogEntryDto> = plugin_logs(&plugin_id);
}

service_command! {
/// Renders one file with an enabled plugin's sandboxed preview contribution (task 0142),
/// mirroring the HTTP `POST /api/v1/plugins/{pluginId}/preview` route.
    [async result] render_plugin_preview(plugin_id: String, request: fm_transport_dto::RenderPluginPreviewRequestDto) -> fm_transport_dto::PluginPreviewResultDto = render_plugin_preview(&plugin_id, request);
}

service_command! {
/// Serves one SVG asset from an enabled plugin's icon theme (task 0095), mirroring the HTTP
/// `GET /api/v1/plugins/{pluginId}/icon-theme/asset` route.
    [sync result] get_plugin_icon_theme_asset(plugin_id: String, path: String) -> String = plugin_icon_theme_asset(&plugin_id, &path);
}

service_command! {
/// Starts a cancellable recursive filename search through the same service
/// method as REST (task 0068).
///
/// Must be `async`: `SearchEngine::start` calls `tokio::task::spawn_blocking`
/// internally, which panics without a live Tokio reactor outside an
/// `async fn` command.
    [async result] start_search(request: StartSearchRequestDto) -> StartSearchResponseDto;
}

service_command! {
/// Cancels a running search through the shared service.
    [sync result] cancel_search(search_id: Uuid) -> ();
}

/// Starts a cancellable directory comparison through the same service
/// method as REST (task 0075).
///
/// Must be `async`: `ComparisonEngine::start` calls `tokio::spawn`
/// internally, which panics without a live Tokio reactor outside an
/// `async fn` command.
#[tauri::command]
pub(crate) async fn start_comparison(
    state: State<'_, AppState>,
    request: StartComparisonRequestDto,
) -> Result<StartComparisonResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_comparison(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Diffs two files read-only (task 0256), identical to `POST /api/v1/file-diff`.
    [async result] diff_files(request: fm_transport_dto::DiffFilesRequestDto) -> fm_transport_dto::DiffFilesResponseDto;
}

service_command! {
/// Further rows of a windowed diff, identical to `POST /api/v1/file-diff/rows`.
    [async result] diff_rows(request: fm_transport_dto::DiffRowsRequestDto) -> fm_transport_dto::DiffRowsResponseDto;
}

service_command! {
/// Releases a windowed diff, identical to `POST /api/v1/file-diff/close`.
    [sync plain] close_diff(request: fm_transport_dto::CloseDiffRequestDto) -> ();
}

service_command! {
/// Returns a bounded, optionally differences-only page of a comparison's
/// results, identical in shape to `GET /api/v1/comparisons/{comparisonId}`.
    [sync result] get_comparison(comparison_id: Uuid, offset: Option<u64>, limit: Option<u16>, differences_only: Option<bool>) -> ComparisonPageDto = get_comparison_page(comparison_id, offset.unwrap_or(0), limit.unwrap_or(200), differences_only.unwrap_or(false));
}

service_command! {
/// Cancels a running comparison through the shared service.
    [sync result] cancel_comparison(comparison_id: Uuid) -> ();
}

service_command! {
/// Proposes a sync plan from a comparison's current results, identical in
/// shape to `POST /api/v1/comparisons/{comparisonId}/sync-plan`.
    [sync result] generate_sync_plan(comparison_id: Uuid, request: GenerateSyncPlanRequestDto) -> SyncPlanDto;
}

service_command! {
/// Applies a (possibly user-edited) sync plan through the shared service,
/// identical in shape to
/// `POST /api/v1/comparisons/{comparisonId}/apply-sync-plan`.
    [sync result] apply_sync_plan(comparison_id: Uuid, request: ApplySyncPlanRequestDto) -> ApplySyncPlanResponseDto;
}

/// Starts a cancellable checksum job through the same service method as
/// REST (task 0077).
///
/// Must be `async` for the same reason as [`start_comparison`]:
/// `ChecksumEngine::start_checksums` calls `tokio::spawn` internally.
#[tauri::command]
pub(crate) async fn start_checksums(
    state: State<'_, AppState>,
    request: StartChecksumRequestDto,
) -> Result<StartChecksumResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_checksums(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Returns a bounded page of a checksum job's results, identical in shape to
/// `GET /api/v1/checksums/{jobId}`.
    [sync result] get_checksums(job_id: Uuid, offset: Option<u64>, limit: Option<u16>) -> ChecksumPageDto = get_checksum_page(job_id, offset.unwrap_or(0), limit.unwrap_or(200));
}

service_command! {
/// Cancels a running checksum job through the shared service.
    [sync result] cancel_checksums(job_id: Uuid) -> ();
}

service_command! {
/// Renders a job's results as checksum-file text, identical in shape to
/// `POST /api/v1/checksums/{jobId}/checksum-file`.
    [sync result] render_checksum_file(job_id: Uuid, request: RenderChecksumFileRequestDto) -> ChecksumFileDto;
}

service_command! {
/// Writes a job's results to a checksum file, identical in shape to
/// `POST /api/v1/checksums/{jobId}/save`.
///
/// Saving goes through the shared service and the provider's `WRITE` path
/// rather than a native Tauri save dialog, so the desktop and web hosts
/// create files by exactly the same audited route (spec §35, task 0077).
    [async result] save_checksum_file(job_id: Uuid, request: SaveChecksumFileRequestDto) -> SaveChecksumFileResponseDto;
}

service_command! {
/// Verifies a job's digests against an existing checksum file, identical in
/// shape to `POST /api/v1/checksums/{jobId}/verify`.
    [sync result] verify_checksum_file(job_id: Uuid, request: VerifyChecksumFileRequestDto) -> VerificationReportDto;
}

/// Starts a cancellable duplicate scan through the shared service.
///
/// Must be `async` for the same reason as [`start_comparison`].
#[tauri::command]
pub(crate) async fn start_duplicate_scan(
    state: State<'_, AppState>,
    request: StartDuplicateScanRequestDto,
) -> Result<StartDuplicateScanResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_duplicate_scan(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Returns a bounded page of a duplicate scan's grouped results, identical
/// in shape to `GET /api/v1/duplicate-scans/{scanId}`.
    [sync result] get_duplicate_scan(scan_id: Uuid, offset: Option<u64>, limit: Option<u16>) -> DuplicatePageDto = get_duplicate_page(scan_id, offset.unwrap_or(0), limit.unwrap_or(200));
}

service_command! {
/// Cancels a running duplicate scan through the shared service.
    [sync result] cancel_duplicate_scan(scan_id: Uuid) -> ();
}

service_command! {
/// Resolves audio-tag and EXIF tokens for multi-rename patterns (task 0267).
    [async result] resolve_metadata_tokens(request: fm_transport_dto::ResolveMetadataTokensRequestDto) -> fm_transport_dto::ResolveMetadataTokensResponseDto;
}

service_command! {
/// Reads which attribute edits a selection supports and each entry's current state (task 0258).
    [async result] inspect_attributes(request: fm_transport_dto::InspectAttributesRequestDto) -> fm_transport_dto::InspectAttributesResponseDto;
}

service_command! {
/// Detects the split set a selection of part files belongs to (task 0257).
    [async result] inspect_split_set(request: fm_transport_dto::InspectSplitSetRequestDto) -> fm_transport_dto::InspectSplitSetResponseDto;
}

service_command! {
/// Counts the entries an attribute change would touch (task 0258).
    [async result] preview_attribute_change(request: fm_transport_dto::PreviewAttributeChangeRequestDto) -> fm_transport_dto::PreviewAttributeChangeResponseDto;
}

service_command! {
/// Reads all EXIF, GPS, IPTC, XMP and ICC tags of an image (task 0273).
    [async result] read_image_metadata(request: fm_transport_dto::ReadImageMetadataRequestDto) -> fm_transport_dto::ImageMetadataDto;
}

service_command! {
/// Reads GPS positions and capture times of many images (task 0276).
    [async result] read_image_gps(request: fm_transport_dto::ReadImageGpsRequestDto) -> fm_transport_dto::ReadImageGpsResponseDto;
}

service_command! {
/// Reads a short display summary of many images for grid captions and tooltips (task 0347).
    [async result] read_image_summaries(request: fm_transport_dto::ReadImageSummariesRequestDto) -> fm_transport_dto::ReadImageSummariesResponseDto;
}

service_command! {
/// Reads a GeoJSON, GPX, KML or KMZ file into GeoJSON features (task 0277).
    [async result] read_geo_file(request: fm_transport_dto::ReadGeoFileRequestDto) -> fm_transport_dto::GeoDocumentDto;
}

service_command! {
/// Searches places with the configured geocoder (task 0532).
    [async result] geocode_places(request: fm_transport_dto::GeocodeRequestDto) -> fm_transport_dto::GeocodeResponseDto;
}

service_command! {
/// The stored automation rules (task 0533).
    [sync result] list_rules() -> Vec<fm_transport_dto::AutomationRuleDto>;
}

service_command! {
/// Adds or replaces a rule.
    [sync result] save_rule(rule: fm_transport_dto::AutomationRuleDto) -> fm_transport_dto::AutomationRuleDto;
}

service_command! {
/// Removes a rule.
    [sync result] delete_rule(rule_id: uuid::Uuid) -> ();
}

#[tauri::command]
pub(crate) fn import_rules(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::ImportRulesRequestDto,
) -> Result<Vec<fm_transport_dto::AutomationRuleDto>, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .import_rules(&request.document)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

service_command! {
/// What a rule would do, without changing anything.
    [async result] dry_run_rule(rule: fm_transport_dto::AutomationRuleDto) -> fm_transport_dto::RuleDryRunDto;
}

#[tauri::command]
pub(crate) fn rule_activity(
    state: tauri::State<'_, crate::AppState>,
) -> Vec<fm_transport_dto::RuleActivityDto> {
    state.service.rule_activity()
}

service_command! {
/// The stored automation recipes (task 0167).
    [sync result] list_recipes() -> Vec<fm_transport_dto::RecipeDto>;
}

service_command! {
/// Adds or replaces a recipe.
    [sync result] save_recipe(recipe: fm_transport_dto::RecipeDto) -> fm_transport_dto::RecipeDto;
}

service_command! {
/// Removes a recipe.
    [sync result] delete_recipe(recipe_id: uuid::Uuid) -> ();
}

#[tauri::command]
pub(crate) fn import_recipes(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::ImportRecipesRequestDto,
) -> Result<Vec<fm_transport_dto::RecipeDto>, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .import_recipes(&request.document)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

service_command! {
/// What a recipe would do, without changing anything.
    [async result] preview_recipe(request: fm_transport_dto::RunRecipeRequestDto) -> fm_transport_dto::RecipePreviewDto;
}

service_command! {
/// Runs a recipe.
    [async result] run_recipe(request: fm_transport_dto::RunRecipeRequestDto) -> fm_transport_dto::RecipeRunDto;
}

service_command! {
/// Where a recipe run is.
    [sync result] get_recipe_run(run_id: uuid::Uuid) -> fm_transport_dto::RecipeRunDto;
}

service_command! {
/// Stops a recipe run.
    [sync result] cancel_recipe_run(run_id: uuid::Uuid) -> ();
}

service_command! {
/// Writes a settings bundle into a folder.
    [async result] export_settings(request: fm_transport_dto::ExportSettingsRequestDto) -> fm_transport_dto::LocationDto;
}

service_command! {
/// What importing a bundle would change.
    [async result] preview_settings_import(request: fm_transport_dto::SettingsBundleRequestDto) -> Vec<fm_transport_dto::SettingsSectionPreviewDto>;
}

service_command! {
/// Imports sections of a bundle.
    [async result] import_settings(request: fm_transport_dto::ImportSettingsRequestDto) -> ();
}

#[tauri::command]
pub(crate) fn list_settings_backups(
    state: tauri::State<'_, crate::AppState>,
) -> Vec<fm_transport_dto::SettingsBackupDto> {
    state.service.list_settings_backups()
}

#[tauri::command]
pub(crate) fn restore_settings_backup(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::RestoreSettingsBackupRequestDto,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .restore_settings_backup(&request.id)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

service_command! {
/// The names and coverage of a font file (task 0520).
    [async result] read_font_info(request: fm_transport_dto::ReadFontInfoRequestDto) -> fm_transport_dto::FontInfoDto;
}

service_command! {
/// The certificates of a file, without private keys (task 0520).
    [async result] read_certificates(request: fm_transport_dto::ReadCertificatesRequestDto) -> fm_transport_dto::CertificateFileDto;
}

service_command! {
/// Headers, body and attachment list of an e-mail file (task 0520).
    [async result] read_mail(request: fm_transport_dto::ReadMailRequestDto) -> fm_transport_dto::MailPreviewDto;
}

service_command! {
/// What an executable or application package is (task 0520).
    [async result] read_executable(request: fm_transport_dto::ReadExecutableRequestDto) -> fm_transport_dto::ExecutableInfoDto;
}

service_command! {
/// The editable tags of audio files (task 0538).
    [async result] read_audio_tags(request: fm_transport_dto::ReadAudioTagsRequestDto) -> Vec<fm_transport_dto::AudioTagsDto>;
}

#[tauri::command]
pub(crate) async fn extract_audio_cover(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::ExtractAudioCoverRequestDto,
) -> Result<fm_transport_dto::LocationDto, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .extract_audio_cover(request.location)
        .await
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Paired devices, devices seen and waiting offers (task 0453).
#[tauri::command]
pub(crate) async fn get_lan_status(
    state: tauri::State<'_, crate::AppState>,
) -> Result<fm_transport_dto::LanStatusDto, fm_transport_dto::ApplicationErrorDto> {
    Ok(state.service.lan_status())
}

/// Switches local-network transfer on or off.
#[tauri::command]
pub(crate) async fn configure_lan(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::ConfigureLanRequestDto,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .configure_lan(request.enabled, &request.device_name)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Shows a pairing code.
#[tauri::command]
pub(crate) async fn open_lan_pairing(
    state: tauri::State<'_, crate::AppState>,
) -> Result<String, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .open_lan_pairing()
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Takes the pairing code back.
#[tauri::command]
pub(crate) async fn close_lan_pairing(
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    {
        state.service.close_lan_pairing();
        Ok(())
    }
}

/// Pairs with a device.
#[tauri::command]
pub(crate) async fn pair_lan_device(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::PairLanDeviceRequestDto,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .pair_lan_device(request.device, &request.code)
        .await
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Changes a paired device.
#[tauri::command]
pub(crate) async fn update_lan_peer(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::UpdateLanPeerRequestDto,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .update_lan_peer(request.device, &request.name, request.auto_accept_folder)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Forgets a paired device.
#[tauri::command]
pub(crate) async fn remove_lan_peer(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::LanDeviceRequestDto,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .remove_lan_peer(request.device)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Sends files to a paired device.
#[tauri::command]
pub(crate) async fn send_to_lan_device(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::SendToLanDeviceRequestDto,
) -> Result<fm_transport_dto::OperationDto, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .send_to_lan_device(request.device, &request.sources)
        .await
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Accepts offered files.
#[tauri::command]
pub(crate) async fn accept_lan_offer(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::AcceptLanOfferRequestDto,
) -> Result<fm_transport_dto::OperationDto, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .accept_lan_offer(request.offer, &request.folder, request.policy)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

/// Declines offered files.
#[tauri::command]
pub(crate) async fn decline_lan_offer(
    state: tauri::State<'_, crate::AppState>,
    request: fm_transport_dto::LanOfferRequestDto,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .decline_lan_offer(request.offer)
        .await
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

service_command! {
/// Reports what converting geographic files would lose (task 0281).
    [async result] preview_geo_conversion(request: fm_transport_dto::PreviewGeoConversionRequestDto) -> fm_transport_dto::PreviewGeoConversionResponseDto;
}

service_command! {
/// Reports sizes and statistics of a minification (task 0282).
    [async result] preview_geo_minify(request: fm_transport_dto::PreviewGeoMinifyRequestDto) -> fm_transport_dto::PreviewGeoMinifyResponseDto;
}

service_command! {
/// Converts GeoJSON text into another text format (task 0281).
    [async result] convert_geo_text(request: fm_transport_dto::ConvertGeoTextRequestDto) -> fm_transport_dto::ConvertGeoTextResponseDto;
}

service_command! {
/// Parses GeoJSON text for live validation in editors (task 0278).
    [async result] parse_geo_text(request: fm_transport_dto::ParseGeoTextRequestDto) -> fm_transport_dto::GeoDocumentDto;
}

/// Starts a cancellable music duplicate scan through the shared service (task 0265).
///
/// Must be `async` so the scan task is spawned on the Tokio runtime.
#[tauri::command]
pub(crate) async fn start_music_duplicate_scan(
    state: State<'_, AppState>,
    request: fm_transport_dto::StartMusicDuplicateScanRequestDto,
) -> Result<fm_transport_dto::StartMusicDuplicateScanResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_music_duplicate_scan(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Returns a bounded page of a music duplicate scan, identical in shape to
/// `GET /api/v1/music-duplicate-scans/{scanId}`.
    [sync result] get_music_duplicate_scan(scan_id: Uuid, offset: Option<u64>, limit: Option<u16>) -> fm_transport_dto::MusicDuplicatePageDto = get_music_duplicate_page(scan_id, offset.unwrap_or(0), limit.unwrap_or(200));
}

service_command! {
/// Cancels a running music duplicate scan through the shared service.
    [sync result] cancel_music_duplicate_scan(scan_id: Uuid) -> ();
}

/// Forgets the remembered view of a folder through the shared service (task 0270).
#[tauri::command]
pub(crate) fn forget_folder_view(
    state: State<'_, AppState>,
    request: fm_transport_dto::ForgetFolderViewRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .forget_folder_view(request.location)
        .map(|_| ())
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Runs a watched-folder settings command or starts a preview job.
    [async result] manage_watched_folders(request: fm_transport_dto::watched_folders::OrganizerRequest) -> fm_transport_dto::watched_folders::OrganizerResponse = watched_folder(request);
}

/// Starts a cancellable snapshot create or compare job through the shared service (task 0268).
///
/// Must be `async` so the job task is spawned on the Tokio runtime.
#[tauri::command]
pub(crate) async fn start_snapshot_job(
    state: State<'_, AppState>,
    request: fm_transport_dto::StartSnapshotJobRequestDto,
) -> Result<fm_transport_dto::StartSnapshotJobResponseDto, ApplicationErrorDto> {
    Ok(state.service.start_snapshot_job(request))
}

service_command! {
/// Returns a bounded page of a snapshot job, identical in shape to
/// `GET /api/v1/snapshot-jobs/{jobId}`.
    [sync result] get_snapshot_job(job_id: Uuid, offset: Option<u64>, limit: Option<u16>) -> fm_transport_dto::SnapshotJobPageDto = get_snapshot_job_page(job_id, offset.unwrap_or(0), limit.unwrap_or(200));
}

service_command! {
/// Cancels a running snapshot job through the shared service.
    [sync result] cancel_snapshot_job(job_id: Uuid) -> ();
}

/// Starts a cancellable broken-link scan through the shared service (task 0266).
///
/// Must be `async` so the scan task is spawned on the Tokio runtime.
#[tauri::command]
pub(crate) async fn start_link_doctor_scan(
    state: State<'_, AppState>,
    request: fm_transport_dto::StartLinkDoctorScanRequestDto,
) -> Result<fm_transport_dto::StartLinkDoctorScanResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_link_doctor_scan(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Returns a bounded page of a broken-link scan, identical in shape to
/// `GET /api/v1/link-doctor-scans/{scanId}`.
    [sync result] get_link_doctor_scan(scan_id: Uuid, offset: Option<u64>, limit: Option<u16>) -> fm_transport_dto::LinkDoctorPageDto = get_link_doctor_page(scan_id, offset.unwrap_or(0), limit.unwrap_or(200));
}

service_command! {
/// Cancels a running broken-link scan through the shared service.
    [sync result] cancel_link_doctor_scan(scan_id: Uuid) -> ();
}

service_command! {
/// Starts a photo annotation job over a consented folder through the shared service (task 0425).
///
/// Must be `async` so the job task is spawned on the Tokio runtime.
    [async result] start_photo_job(request: fm_transport_dto::PhotoRootRequestDto) -> fm_transport_dto::StartPhotoJobResponseDto;
}

service_command! {
/// Estimates a photo job over a folder before it is confirmed.
    [async result] estimate_photo_job(request: fm_transport_dto::PhotoRootRequestDto) -> fm_transport_dto::PhotoEstimateDto;
}

service_command! {
/// Returns the progress of a photo job, identical in shape to `GET /api/v1/photo-jobs/{jobId}`.
    [async result] get_photo_job(job_id: Uuid) -> fm_transport_dto::PhotoJobProgressDto = photo_job_progress(job_id);
}

service_command! {
/// Returns a page of the failures of a photo job.
    [async result] get_photo_job_failures(job_id: Uuid, offset: Option<u64>, limit: Option<u16>) -> fm_transport_dto::PhotoFailuresPageDto = photo_job_failures(job_id, offset.unwrap_or(0), limit.unwrap_or(100));
}

service_command! {
/// Cancels a running photo job.
    [async result] cancel_photo_job(job_id: Uuid) -> ();
}

service_command! {
/// Tags, caption and capture time of many photos, from the index only.
    [async result] get_photo_briefs(request: fm_transport_dto::PhotoBriefsRequestDto) -> fm_transport_dto::PhotoBriefsResponseDto = photo_briefs(request);
}

service_command! {
/// Groups photos by what they show, their tags and when they were taken, with a 2D map.
    [async result] get_photo_clusters(request: fm_transport_dto::PhotoClustersRequestDto) -> fm_transport_dto::PhotoClustersResponseDto = photo_clusters(request);
}

service_command! {
/// Returns what the photo index holds for one photo.
    [async result] get_photo_record(request: fm_transport_dto::PhotoLocationRequestDto) -> fm_transport_dto::PhotoRecordResponseDto = photo_record(request);
}

service_command! {
/// Lists photos by where they came from, newest first, with totals.
    [async result] list_photos_by_source(request: fm_transport_dto::PhotoSourceQueryRequestDto) -> fm_transport_dto::PhotoSourcePageDto = photos_by_source(request);
}

service_command! {
/// Every photo a source filter matches (bounded), for selecting them all.
    [async result] select_photos_by_source(request: fm_transport_dto::PhotoSourceSelectionRequestDto) -> fm_transport_dto::PhotoSourceSelectionDto;
}

service_command! {
/// Marks photos "this is mine", or takes the mark off.
    [async result] mark_photos_mine(request: fm_transport_dto::PhotoSourceMarkRequestDto) -> fm_transport_dto::PhotoSourceMarkResponseDto;
}

service_command! {
/// Takes reused captions off photos so the next job with captions makes real ones.
    [async result] reset_reused_photo_captions(request: fm_transport_dto::PhotoCaptionResetRequestDto) -> fm_transport_dto::PhotoCaptionResetResponseDto;
}

service_command! {
/// Lists sidecars below a folder whose photo is gone.
    [async result] get_photo_orphans(request: fm_transport_dto::PhotoOrphansRequestDto) -> fm_transport_dto::PhotoOrphansPageDto = photo_orphans(request);
}

service_command! {
/// Previews what writing the photo index back to the person's files would add where.
    [async result] preview_photo_write_back(request: fm_transport_dto::PhotoWriteBackRequestDto) -> fm_transport_dto::PhotoWriteBackPreviewDto;
}

service_command! {
/// Starts the write-back of selected photos as an operation (async: it submits to the scheduler).
    [async result] start_photo_write_back(request: fm_transport_dto::PhotoWriteBackRequestDto, idempotency_key: Option<String>) -> fm_transport_dto::StartPhotoWriteBackResponseDto;
}

service_command! {
/// The rating, pick flag and colour label of photos.
    [async result] read_photo_culling(request: fm_transport_dto::ReadPhotoCullingRequestDto) -> fm_transport_dto::ReadPhotoCullingResponseDto;
}

service_command! {
/// The sidecars that would travel with an operation's sources.
    [async result] get_operation_companions(request: fm_transport_dto::OperationCompanionsRequestDto) -> fm_transport_dto::OperationCompanionsResponseDto = operation_companions(request);
}

service_command! {
/// Forgets the photo data of a folder.
    [async result] exclude_photo_folder(request: fm_transport_dto::PhotoLocationRequestDto) -> fm_transport_dto::PhotoExclusionResponseDto;
}

service_command! {
/// Finds photos by what they show, with a text query.
    [async result] search_photos(request: fm_transport_dto::PhotoSearchRequestDto) -> fm_transport_dto::PhotoSearchResponseDto;
}

service_command! {
/// Searches for files that could replace a missing link target.
    [async result] find_link_replacements(request: fm_transport_dto::FindLinkReplacementsRequestDto) -> fm_transport_dto::FindLinkReplacementsResponseDto;
}

service_command! {
/// Returns safe generation-provider defaults, equivalent to the HTTP API.
    [sync plain] list_llm_profile_presets() -> Vec<LlmProfilePresetDto>;
}

service_command! {
/// Reads the installation's first-run AI setup state.
    [sync result] llm_discovery_status() -> fm_transport_dto::LlmDiscoveryStatusDto;
}

service_command! {
/// Lists local servers that responded to a predefined model-list request.
    [async result] detect_local_llm_servers() -> Vec<fm_transport_dto::DetectedLlmServerDto>;
}

service_command! {
/// Saves an explicit first-run AI setup decision.
    [sync result] choose_llm_discovery(choice: fm_transport_dto::LlmDiscoveryChoiceDto) -> ();
}

service_command! {
/// Lists saved generation profiles without credential identifiers.
    [sync result] list_llm_profiles() -> Vec<LlmProfileDto>;
}

service_command! {
/// Creates a named generation profile.
    [async result] create_llm_profile(request: SaveLlmProfileRequestDto) -> LlmProfileDto;
}

service_command! {
/// Updates a named generation profile.
    [async result] update_llm_profile(profile_id: Uuid, request: SaveLlmProfileRequestDto) -> LlmProfileDto;
}

service_command! {
/// Deletes a profile with explicit credential handling.
    [async result] delete_llm_profile(profile_id: Uuid, request: DeleteLlmProfileRequestDto) -> ();
}

service_command! {
/// Persists a credential-free profile clone.
    [sync result] clone_llm_profile(profile_id: Uuid) -> LlmProfileDto;
}

service_command! {
/// Returns non-secret export configuration.
    [sync result] export_llm_profile(profile_id: Uuid) -> LlmProfileExportDto;
}

service_command! {
/// Classifies an endpoint URL as local or cloud, with the rule that governs consent.
    [sync result] classify_llm_endpoint(base_url: String) -> LlmEndpointLocalityDto = classify_llm_endpoint(&base_url);
}

service_command! {
/// Lists the role bindings (chat, embeddings).
    [sync result] list_llm_roles() -> LlmRolesDto;
}

service_command! {
/// Binds a role to an endpoint and model.
    [sync result] set_llm_role(role: LlmRoleDto, request: SaveLlmRoleRequestDto) -> LlmRolesDto;
}

service_command! {
/// Clears a role binding.
    [sync result] clear_llm_role(role: LlmRoleDto) -> LlmRolesDto;
}

service_command! {
/// Records consent for a profile's cloud host from the endpoint editor.
    [sync result] grant_llm_profile_consent(profile_id: Uuid) -> LlmProfileDto;
}

service_command! {
/// Activates a profile and records informed cloud consent when supplied.
    [sync result] activate_llm_profile(profile_id: Uuid, consent: bool) -> LlmProfileDto;
}

service_command! {
/// Runs the bounded synthetic compatibility probe.
    [async result] test_llm_profile(profile_id: Uuid) -> LlmProfileTestResultDto;
}

service_command! {
/// Discovers provider model identifiers without sending a generation prompt.
    [async result] discover_llm_profile_models(profile_id: Uuid) -> Vec<String>;
}

service_command! {
/// Discovers provider models for an unsaved profile draft.
    [async result] discover_llm_profile_draft_models(request: SaveLlmProfileRequestDto) -> Vec<String>;
}

service_command! {
/// Discovers bounded advertised limits for the selected model in a draft.
    [async result] discover_llm_profile_draft_model_limits(request: SaveLlmProfileRequestDto) -> LlmModelLimitsDto;
}

service_command! {
/// Prepares representative key passages without contacting a generation endpoint.
    [async result] preview_document_summary(request: PreviewDocumentSummaryRequestDto) -> DocumentSummaryPreviewDto = preview_document_summary(&desktop_semantic_access(), request);
}

service_command! {
/// Generates and publishes a confirmed representative summary.
    [async result] generate_document_summary(request: GenerateDocumentSummaryRequestDto) -> DocumentSummaryDto = generate_document_summary(&desktop_semantic_access(), request);
}

service_command! {
/// Reads the current generated summary for one authorized occurrence.
    [async result] get_document_summary(request: GetDocumentSummaryRequestDto) -> Option<DocumentSummaryDto> = get_document_summary(&desktop_semantic_access(), request);
}

service_command! {
/// Reports whether themes are available for a scope and its current index revision.
    [async result] get_corpus_theme_status(request: fm_transport_dto::GetCorpusThemeStatusRequestDto) -> fm_transport_dto::CorpusThemeStatusDto = get_corpus_theme_status(&desktop_semantic_access(), request);
}

service_command! {
/// Lists the authorized sources contributing to one theme.
    [async result] get_corpus_theme_sources(request: fm_transport_dto::GetCorpusThemeSourcesRequestDto) -> fm_transport_dto::CorpusThemeSourcesDto = get_corpus_theme_sources(&desktop_semantic_access(), request);
}

service_command! {
/// Discovers labelled themes across the authorized chunks of a scope.
    [async result] analyze_corpus_themes(request: fm_transport_dto::AnalyzeCorpusThemesRequestDto) -> fm_transport_dto::CorpusThemesResponseDto = analyze_corpus_themes(&desktop_semantic_access(), request);
}

service_command! {
/// Groups the authorized documents of a scope by the concepts of a SKOS vocabulary.
    [async result] analyze_vocabulary_themes(request: fm_transport_dto::AnalyzeVocabularyThemesRequestDto) -> fm_transport_dto::VocabularyThemesResponseDto = analyze_vocabulary_themes(&desktop_semantic_access(), request);
}

service_command! {
/// Records analyst feedback on one vocabulary passage.
    [async result] record_analyst_decision(request: fm_transport_dto::RecordAnalystDecisionRequestDto) -> fm_transport_dto::AnalystDecisionAckDto = record_analyst_decision(&desktop_semantic_access(), request);
}

service_command! {
/// Applies confirmed and rejected passages as concept examples.
    [async result] apply_analyst_examples(request: fm_transport_dto::ApplyAnalystExamplesRequestDto) -> fm_transport_dto::ApplyAnalystExamplesResponseDto = apply_analyst_examples(&desktop_semantic_access(), request);
}

service_command! {
/// Starts verifying concept passages with an LLM profile.
    [async result] verify_concept_hits(request: fm_transport_dto::VerifyConceptHitsRequestDto) -> fm_transport_dto::VerifyConceptHitsResponseDto = verify_concept_hits(&desktop_semantic_access(), request);
}

service_command! {
/// Case files: list cases.
    [async result] list_cases(request: fm_transport_dto::ListCasesRequestDto) -> Vec<fm_transport_dto::CaseDto> = list_cases(&desktop_semantic_access(), request);
}

service_command! {
/// Case files: update case.
    [async result] update_case(request: fm_transport_dto::UpdateCaseRequestDto) -> fm_transport_dto::CaseDto = update_case(&desktop_semantic_access(), request);
}

service_command! {
/// Case files: export case.
    [async result] export_case(request: fm_transport_dto::ExportCaseRequestDto) -> fm_transport_dto::ExportedCaseDto = export_case(&desktop_semantic_access(), request);
}

service_command! {
/// Case files: verify case manifest.
    [async result] verify_case_manifest(request: fm_transport_dto::VerifyManifestRequestDto) -> fm_transport_dto::ManifestCheckDto = verify_case_manifest(&desktop_semantic_access(), request);
}

service_command! {
/// Concept matches over time, sources and each other.
    [async result] analyze_concept_counts(request: fm_transport_dto::ConceptAnalysisRequestDto) -> fm_transport_dto::ConceptAnalysisDto = concept_analysis(&desktop_semantic_access(), request);
}

service_command! {
/// Lists a concept's matching records, or opens one.
    [async result] list_concept_records(request: fm_transport_dto::ConceptRecordsRequestDto) -> fm_transport_dto::ConceptRecordsDto = concept_records(&desktop_semantic_access(), request);
}

service_command! {
/// The sentence of a passage closest to a concept.
    [async result] find_best_sentence(request: fm_transport_dto::BestSentenceRequestDto) -> fm_transport_dto::BestSentenceDto = best_sentence(&desktop_semantic_access(), request);
}

service_command! {
/// The background vocabulary labelling jobs.
    [sync plain] get_labelling_jobs() -> fm_transport_dto::LabellingJobsDto = labelling_jobs();
}

service_command! {
/// Stops a background labelling job.
    [sync result] cancel_labelling_job(request: fm_transport_dto::CancelLabellingJobRequestDto) -> fm_transport_dto::LabellingJobsDto = cancel_labelling_job(&request);
}

service_command! {
/// Progress of the latest stance verification job.
    [sync plain] get_stance_job_status(request: fm_transport_dto::StanceJobRequestDto) -> fm_transport_dto::StanceJobStatusDto = stance_job_status(&request);
}

service_command! {
/// Stops the stance verification job.
    [sync result] cancel_stance_job(request: fm_transport_dto::StanceJobRequestDto) -> fm_transport_dto::StanceJobStatusDto = cancel_stance_job(&request);
}

service_command! {
/// Replaces a model's stance with the person's own.
    [async result] overrule_stance(request: fm_transport_dto::OverruleStanceRequestDto) -> fm_transport_dto::StanceDto = overrule_stance(&desktop_semantic_access(), request);
}

service_command! {
/// Draws or re-reads a seeded concept review sample.
    [async result] sample_concept_hits(request: fm_transport_dto::SampleConceptHitsRequestDto) -> fm_transport_dto::ConceptReviewSampleDto = sample_concept_hits(&desktop_semantic_access(), request);
}

service_command! {
/// Exports the themes of a scope to a file.
    [async result] export_corpus_themes(request: fm_transport_dto::ExportCorpusThemesRequestDto) -> fm_transport_dto::ExportCorpusThemesResponseDto = export_corpus_themes(&desktop_semantic_access(), request);
}

service_command! {
/// Previews authorized local evidence before grounded generation.
    [async result] preview_rag(request: fm_transport_dto::PreviewRagRequestDto, operation_id: Uuid) -> fm_transport_dto::RagPreviewDto = preview_rag_operation(&desktop_semantic_access(), request, operation_id);
}

service_command! {
/// Generates one read-only grounded answer.
    [async result] generate_rag_answer(request: fm_transport_dto::GenerateRagAnswerRequestDto, operation_id: Uuid) -> fm_transport_dto::GenerateRagAnswerResponseDto = generate_rag_answer_operation(&desktop_semantic_access(), request, operation_id);
}

/// Cancels a running grounded Ask preview or generation operation.
#[tauri::command]
pub(crate) fn cancel_rag(state: State<'_, AppState>, operation_id: Uuid) {
    state.service.cancel_rag_operation(operation_id);
}

/// Persists one server-authored ephemeral Ask conversation.
#[tauri::command]
pub(crate) async fn save_rag_conversation(
    state: State<'_, AppState>,
    request: fm_transport_dto::SaveRagConversationRequestDto,
) -> Result<fm_transport_dto::SavedRagConversationDto, ApplicationErrorDto> {
    state
        .service
        .save_rag_conversation(&desktop_semantic_access(), request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists caller-owned saved Ask conversations.
#[tauri::command]
pub(crate) async fn list_saved_rag_conversations(
    state: State<'_, AppState>,
    workspace_id: Uuid,
) -> Result<Vec<fm_transport_dto::SavedRagConversationDto>, ApplicationErrorDto> {
    state
        .service
        .list_saved_rag_conversations(&desktop_semantic_access(), workspace_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes one caller-owned saved Ask conversation.
#[tauri::command]
pub(crate) async fn delete_rag_conversation(
    state: State<'_, AppState>,
    request: fm_transport_dto::DeleteRagConversationRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_rag_conversation(&desktop_semantic_access(), request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

service_command! {
/// Resolves one opaque citation against current local authorization.
    [async result] resolve_rag_citation(request: fm_transport_dto::ResolveRagCitationRequestDto) -> fm_transport_dto::ResolvedRagCitationDto = resolve_rag_citation(&desktop_semantic_access(), request);
}

/// Reports independent knowledge retrieval and answer capabilities.
#[tauri::command]
pub(crate) async fn get_knowledge_capabilities(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::KnowledgeCapabilitiesDto, ApplicationErrorDto> {
    Ok(state.service.knowledge_capabilities().await)
}

service_command! {
/// Lists indexed roots a knowledge search may be scoped to.
    [async result] list_knowledge_roots(request: fm_transport_dto::ListKnowledgeRootsRequestDto) -> Vec<fm_transport_dto::KnowledgeRootDto> = list_knowledge_roots(&desktop_semantic_access(), request);
}

/// Interprets DSL or natural-language composer text without an LLM.
#[tauri::command]
pub(crate) async fn parse_knowledge_query(
    state: State<'_, AppState>,
    request: fm_transport_dto::ParseKnowledgeQueryRequestDto,
) -> Result<fm_transport_dto::KnowledgeQueryInterpretationDto, ApplicationErrorDto> {
    Ok(state.service.parse_knowledge_query(request))
}

service_command! {
/// Builds the deterministic retrieval plan without executing it.
    [async result] plan_knowledge_search(request: fm_transport_dto::PlanKnowledgeSearchRequestDto) -> fm_transport_dto::KnowledgeSearchPlanDto = plan_knowledge_search(&desktop_semantic_access(), request);
}

service_command! {
/// Executes one search-only knowledge retrieval.
    [async result] execute_knowledge_search(request: fm_transport_dto::ExecuteKnowledgeSearchRequestDto) -> fm_transport_dto::KnowledgeSearchResultDto = execute_knowledge_search(&desktop_semantic_access(), request);
}

/// Cancels one running or not-yet-started knowledge search.
#[tauri::command]
pub(crate) async fn cancel_knowledge_search(
    state: State<'_, AppState>,
    request: fm_transport_dto::CancelKnowledgeSearchRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state.service.cancel_knowledge_search(request);
    Ok(())
}

service_command! {
/// Resolves one opaque evidence source into an exact navigable location.
    [async result] resolve_knowledge_source(request: fm_transport_dto::ResolveKnowledgeSourceRequestDto) -> fm_transport_dto::KnowledgeSourceLocationDto = resolve_knowledge_source(&desktop_semantic_access(), request);
}

service_command! {
/// Generates one optional answer from an already-inspected evidence set.
///
/// Behaviorally identical to `POST /api/v1/semantic/knowledge/answer`: the
/// answer comes from the cached evidence set named by its fingerprint, and
/// retrieval is never rerun here.
    [async result] generate_knowledge_answer(request: fm_transport_dto::GenerateKnowledgeAnswerRequestDto) -> fm_transport_dto::KnowledgeAnswerDto = generate_knowledge_answer(&desktop_semantic_access(), request);
}

/// Cancels one running or not-yet-started knowledge answer.
#[tauri::command]
pub(crate) async fn cancel_knowledge_answer(
    state: State<'_, AppState>,
    request: fm_transport_dto::CancelKnowledgeAnswerRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state.service.cancel_knowledge_answer(request);
    Ok(())
}

service_command! {
/// Lists every stored connection profile with its current runtime status,
/// identical in shape to `GET /api/v1/connections` (task 0103).
    [async result] list_connections() -> Vec<ConnectionDto>;
}

service_command! {
/// Creates and persists a new connection profile, identical in shape to
/// `POST /api/v1/connections`.
    [async result] create_connection(request: CreateConnectionRequestDto) -> ConnectionDto;
}

service_command! {
/// Loads a single connection profile by id, identical in shape to
/// `GET /api/v1/connections/{connectionId}`.
    [async result] get_connection(connection_id: Uuid) -> ConnectionDto;
}

service_command! {
/// Updates an existing connection profile, identical in shape to
/// `PUT /api/v1/connections/{connectionId}`.
    [async result] update_connection(connection_id: Uuid, request: UpdateConnectionRequestDto) -> ConnectionDto;
}

service_command! {
/// Deletes a connection profile and its stored credential, if any, identical
/// in shape to `DELETE /api/v1/connections/{connectionId}`.
    [async result] delete_connection(connection_id: Uuid) -> ();
}

service_command! {
/// Attempts to connect, identical in shape to
/// `POST /api/v1/connections/{connectionId}/connect`. See
/// `fm_connections::ConnectionService`'s documentation for the honest scope
/// of this operation before task 0104/0106 register a real protocol dialer.
    [async result] connect_connection(connection_id: Uuid) -> ConnectionDto;
}

service_command! {
/// Marks a connection as disconnected, identical in shape to
/// `POST /api/v1/connections/{connectionId}/disconnect`.
    [async result] disconnect_connection(connection_id: Uuid) -> ConnectionDto;
}

service_command! {
/// Checks whether a connection's configuration and credential are currently
/// usable, without changing its tracked status, identical in shape to
/// `POST /api/v1/connections/{connectionId}/test`.
    [async result] test_connection(connection_id: Uuid) -> ConnectionDto;
}

service_command! {
/// Probes an SSH connection's currently presented host key without
/// authenticating, identical in shape to
/// `POST /api/v1/connections/{connectionId}/hostKey/probe` (task 0104, spec
/// §6.4).
    [async result] probe_ssh_host_key(connection_id: Uuid) -> HostKeyProbeDto;
}

service_command! {
/// Accepts (persists) a host-key fingerprint for an SSH connection,
/// identical in shape to
/// `POST /api/v1/connections/{connectionId}/hostKey/accept` (task 0104,
/// spec §6.4).
    [async result] accept_ssh_host_key(connection_id: Uuid, request: AcceptSshHostKeyRequestDto) -> () = accept_ssh_host_key(connection_id, request.fingerprint);
}

service_command! {
/// Lists the hosts of `~/.ssh/config` and what importing each would do, identical in shape to
/// `GET /api/v1/sshConfig` (task 0505).
    [async result] preview_ssh_config_import() -> SshConfigPreviewDto;
}

service_command! {
/// Creates or updates a saved connection per requested host of `~/.ssh/config`, identical in
/// shape to `POST /api/v1/sshConfig/import` (task 0505).
    [async result] import_ssh_config(request: ImportSshConfigRequestDto) -> SshConfigImportResultDto = import_ssh_config(request.aliases);
}

service_command! {
/// Delivers the person's answers to a round of SSH login questions, or cancels it, identical in
/// shape to `POST /api/v1/sshPrompts/{promptId}/answer` (task 0505).
    [sync result] answer_ssh_prompt(prompt_id: Uuid, request: AnswerSshPromptRequestDto) -> () = answer_ssh_prompt(prompt_id, request.answers);
}

service_command! {
/// Begins a OneDrive OAuth authorization attempt for a saved connection,
/// identical in shape to
/// `POST /api/v1/connections/{connectionId}/onedrive/authorize` (task
/// 0110). Returns the Microsoft authorization URL for the frontend/host to
/// open in the system browser; this command never opens one itself.
    [async result] begin_onedrive_authorization(connection_id: Uuid) -> BeginOneDriveAuthorizationResponseDto;
}

service_command! {
/// Lists the drives a OneDrive connection can be rooted at, identical in shape to
/// `GET /api/v1/connections/{connectionId}/onedrive/drives` (task 0507).
    [async result] list_onedrive_drives(connection_id: Uuid) -> OneDriveDriveOptionsDto = onedrive_drive_options(connection_id);
}

service_command! {
/// Polls a OneDrive authorization attempt's current status, identical in
/// shape to `GET /api/v1/onedrive/authorizations/{attemptId}` (task 0110).
    [async result] get_onedrive_authorization_attempt(attempt_id: Uuid) -> OneDriveAuthorizationAttemptDto = onedrive_authorization_attempt(attempt_id);
}

service_command! {
/// Cancels a pending OneDrive authorization attempt, identical in shape to
/// `POST /api/v1/onedrive/authorizations/{attemptId}/cancel` (task 0110).
    [async result] cancel_onedrive_authorization(attempt_id: Uuid) -> OneDriveAuthorizationAttemptDto;
}

/// One native menu bar click (task 0133), streamed to the frontend over
/// [`subscribe_native_menu_actions`]'s channel rather than the global
/// `emit`/`listen` event API, matching this app's existing IPC convention
/// (see `event_stream.rs`, `open_embedded_terminal`).
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NativeMenuActionEvent {
    id: String,
}

/// Subscribes the calling window's frontend to native menu action clicks (task 0133). Called
/// once per window at startup; a reload of that window replaces its subscription.
#[tauri::command]
pub(crate) fn subscribe_native_menu_actions<R: Runtime>(
    registry: State<'_, NativeMenuActionChannel>,
    window: Window<R>,
    channel: Channel<NativeMenuActionEvent>,
) {
    registry.set(window.label(), channel);
}

/// Builds the callback [`set_native_menu`] hands to
/// `FileManagerService::install_native_menu`: handles host recovery actions
/// directly and forwards ordinary action ids over the channel `channel_for_click` picks when the
/// click happens (the focused window's), so every window receives its own menu clicks.
fn native_menu_action_callback(
    channel_for_click: Arc<dyn Fn() -> Option<Channel<NativeMenuActionEvent>> + Send + Sync>,
    reload_webview: Arc<dyn Fn() + Send + Sync>,
) -> Arc<dyn Fn(String) + Send + Sync> {
    Arc::new(move |id: String| {
        if id == RELOAD_WEBVIEW_MENU_ID {
            reload_webview();
        } else if let Some(channel) = channel_for_click() {
            let _ = channel.send(NativeMenuActionEvent { id });
        }
    })
}

/// The label of the app's focused webview window, if any.
fn focused_window_label<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    app.webview_windows()
        .into_values()
        .find(|window| window.is_focused().unwrap_or(false))
        .map(|window| window.label().to_owned())
}

/// Initializes the platform-specific window handle for native integrations
/// (task 0131, Windows). Called by the frontend during app initialization
/// to set up the native menu bar hook point.
#[tauri::command]
#[cfg(target_os = "windows")]
pub(crate) fn initialize_window_handle<R: Runtime>(
    state: State<'_, AppState>,
    window: Window<R>,
) -> Result<(), ApplicationErrorDto> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;

    let adapter = state.service.platform_adapter();
    if let Ok(window_handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = window_handle.as_raw()
    {
        // Downcast the adapter to Windows adapter using Any trait
        let adapter_any: &dyn Any = adapter.as_ref();
        if let Some(win_adapter) =
            adapter_any.downcast_ref::<fm_platform_windows::WindowsPlatformAdapter>()
        {
            // SAFETY: handle.hwnd is a valid window handle provided by Tauri.
            // Convert the opaque NonZeroIsize from raw_window_handle to windows-sys HWND.
            let hwnd = handle.hwnd.get() as HWND;
            win_adapter.set_window_handle(hwnd);
        }
    }
    Ok(())
}

/// No-op on non-Windows platforms.
#[tauri::command]
#[cfg(not(target_os = "windows"))]
pub(crate) fn initialize_window_handle<R: Runtime>(
    _state: State<'_, AppState>,
    _window: Window<R>,
) -> Result<(), ApplicationErrorDto> {
    Ok(())
}

/// Installs (or replaces) the native menu bar (task 0133) from `spec`, built
/// by the frontend from the action registry (task 0049). Native menu APIs
/// require the main thread, so this follows the same
/// `run_on_main_thread`-plus-`oneshot` pattern as [`start_native_drag`].
#[tauri::command]
pub(crate) async fn set_native_menu<R: Runtime>(
    state: State<'_, AppState>,
    app: AppHandle<R>,
    spec: fm_domain::NativeMenuSpec,
) -> Result<(), ApplicationErrorDto> {
    let service = Arc::clone(&state.service);
    let reload_app = app.clone();
    let reload_webview = Arc::new(move || reload_focused_webview(&reload_app));
    let click_app = app.clone();
    let channel_for_click = Arc::new(move || {
        click_app
            .state::<NativeMenuActionChannel>()
            .for_window(focused_window_label(&click_app).as_deref())
    });
    let on_action = native_menu_action_callback(channel_for_click, reload_webview);
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let result = service.install_native_menu(&spec, on_action);
        let _ = sender.send(result);
    })
    .map_err(|_| fm_application::ApplicationError::Internal.into_dto(Uuid::new_v4()))?;
    receiver
        .await
        .map_err(|_| fm_application::ApplicationError::Internal.into_dto(Uuid::new_v4()))?
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

fn reload_focused_webview<R: Runtime>(app: &AppHandle<R>) {
    let windows = app.webview_windows();
    let window = windows
        .values()
        .find(|window| window.is_focused().unwrap_or(false))
        .or_else(|| windows.values().next());
    if let Some(window) = window
        && let Err(error) = window.reload()
    {
        tracing::error!(%error, window = window.label(), "failed to reload webview");
    }
}

// The vault (task 0555).
fn clipboard_failed() -> fm_transport_dto::ApplicationErrorDto {
    fm_application::ApplicationError::PlatformOperationFailed(
        "the clipboard is not available".to_owned(),
    )
    .into_dto(uuid::Uuid::new_v4())
}

/// Puts a vault secret on the clipboard. The webview may refuse this once the secret has been
/// fetched, so the host writes it, and takes it off again (task 0555).
#[tauri::command]
pub(crate) fn set_clipboard_text<R: Runtime>(
    app: AppHandle<R>,
    text: String,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    crate::secret_clipboard::copy(&app, text).map_err(|()| clipboard_failed())
}

/// Empties the clipboard if it still holds `expected`.
#[tauri::command]
pub(crate) fn clear_clipboard_text(
    expected: String,
) -> Result<(), fm_transport_dto::ApplicationErrorDto> {
    crate::secret_clipboard::clear(&expected).map_err(|()| clipboard_failed())
}

/// Where the vault is and whether it is open.
#[tauri::command]
pub(crate) async fn get_vault_status(
    state: tauri::State<'_, AppState>,
) -> Result<fm_transport_dto::VaultStatusDto, fm_transport_dto::ApplicationErrorDto> {
    Ok(state.service.vault_status().await)
}

/// The unlocked Cryptomator vaults (task 0535).
#[tauri::command]
pub(crate) async fn get_encrypted_folders(
    state: tauri::State<'_, AppState>,
) -> Result<fm_transport_dto::EncryptedFoldersDto, fm_transport_dto::ApplicationErrorDto> {
    Ok(state.service.encrypted_folders())
}

/// Drops a Cryptomator vault's keys.
#[tauri::command]
pub(crate) async fn lock_encrypted_folder(
    state: tauri::State<'_, AppState>,
    request: fm_transport_dto::EncryptedFolderLockRequestDto,
) -> Result<fm_transport_dto::EncryptedFoldersDto, fm_transport_dto::ApplicationErrorDto> {
    Ok(state.service.lock_encrypted_folder(request.location))
}

/// Sets how long an unused Cryptomator vault stays open.
#[tauri::command]
pub(crate) async fn set_encrypted_folder_settings(
    state: tauri::State<'_, AppState>,
    request: fm_transport_dto::EncryptedFolderSettingsDto,
) -> Result<fm_transport_dto::EncryptedFoldersDto, fm_transport_dto::ApplicationErrorDto> {
    state
        .service
        .set_encrypted_folder_idle_minutes(request.idle_minutes)
        .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
}

service_command! {
    [async result] inspect_encrypted_folder(request: fm_transport_dto::EncryptedFolderInspectRequestDto) -> fm_transport_dto::EncryptedFolderInspectionDto;
}
service_command! {
    [async result] unlock_encrypted_folder(request: fm_transport_dto::EncryptedFolderOpenRequestDto) -> fm_transport_dto::EncryptedFolderDto;
}
service_command! {
    [async result] create_encrypted_folder(request: fm_transport_dto::EncryptedFolderOpenRequestDto) -> fm_transport_dto::EncryptedFolderCreatedDto;
}
service_command! {
    [async result] change_encrypted_folder_passphrase(request: fm_transport_dto::EncryptedFolderPassphraseRequestDto) -> ();
}

/// Forgets the open vault.
#[tauri::command]
pub(crate) async fn lock_vault(
    state: tauri::State<'_, AppState>,
) -> Result<fm_transport_dto::VaultStatusDto, fm_transport_dto::ApplicationErrorDto> {
    Ok(state.service.lock_vault().await)
}

service_command! {
    [async result] create_vault(request: fm_transport_dto::VaultOpenRequestDto) -> fm_transport_dto::VaultStatusDto;
}
service_command! {
    [async result] unlock_vault(request: fm_transport_dto::VaultOpenRequestDto) -> fm_transport_dto::VaultStatusDto;
}
service_command! {
    [async result] probe_vault_file(request: fm_transport_dto::VaultPathRequestDto) -> fm_transport_dto::VaultFileDto;
}
service_command! {
    [async result] set_vault_settings(request: fm_transport_dto::VaultSettingsRequestDto) -> fm_transport_dto::VaultStatusDto;
}
service_command! {
    [async result] reload_vault() -> ();
}
service_command! {
    [async result] search_vault_items(request: fm_transport_dto::VaultSearchRequestDto) -> fm_transport_dto::VaultItemListDto;
}
service_command! {
    [async result] get_vault_item(request: fm_transport_dto::VaultItemRequestDto) -> fm_transport_dto::VaultItemDto;
}
service_command! {
    [async result] save_vault_item(request: fm_transport_dto::VaultSaveItemRequestDto) -> fm_transport_dto::VaultItemDto;
}
service_command! {
    [async result] delete_vault_item(request: fm_transport_dto::VaultItemRequestDto) -> ();
}
service_command! {
    [async result] reveal_vault_secret(request: fm_transport_dto::VaultRevealRequestDto) -> fm_transport_dto::VaultSecretDto;
}
service_command! {
    [async result] set_vault_recovery_code_used(request: fm_transport_dto::VaultRecoveryCodeRequestDto) -> fm_transport_dto::VaultItemDto;
}
service_command! {
    [async result] get_vault_totp_code(request: fm_transport_dto::VaultItemRequestDto) -> fm_transport_dto::VaultTotpCodeDto = vault_totp_code(request);
}
service_command! {
    [async result] change_vault_password(request: fm_transport_dto::VaultChangePasswordRequestDto) -> ();
}
service_command! {
    [async result] unlock_vault_with_keychain(request: fm_transport_dto::VaultPathRequestDto) -> fm_transport_dto::VaultStatusDto;
}
service_command! {
    [async result] set_vault_keychain(request: fm_transport_dto::VaultKeychainRequestDto) -> fm_transport_dto::VaultStatusDto;
}
service_command! {
    [async result] preview_vault_import(request: fm_transport_dto::VaultImportRequestDto) -> fm_transport_dto::VaultImportPreviewDto;
}
service_command! {
    [async result] import_into_vault(request: fm_transport_dto::VaultImportRequestDto) -> fm_transport_dto::VaultImportResultDto;
}
service_command! {
    [sync result] generate_vault_password(options: fm_transport_dto::VaultPasswordOptionsDto) -> fm_transport_dto::VaultSecretDto;
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tauri::ipc::InvokeResponseBody;

    use super::*;

    #[test]
    fn worker_device_comes_from_the_observed_backend_not_the_platform() {
        let root = tempfile::tempdir().unwrap();
        let runtime = root.path().join("worker-runtime");
        std::fs::create_dir(&runtime).unwrap();
        let marker = root.path().join("zvec/model-reindex-pending");
        assert_eq!(last_gemma_worker_device(Some(&marker)).unwrap(), None);
        std::fs::write(
            runtime.join("gemma-backend"),
            "google/embeddinggemma-2 (FP32 Metal)\n",
        )
        .unwrap();
        assert_eq!(
            last_gemma_worker_device(Some(&marker)).unwrap(),
            Some("metal")
        );
        std::fs::write(
            runtime.join("gemma-backend"),
            "google/embeddinggemma-2 (native CPU) [Metal unavailable; CPU fallback]\n",
        )
        .unwrap();
        assert_eq!(
            last_gemma_worker_device(Some(&marker)).unwrap(),
            Some("cpu")
        );
        std::fs::write(
            runtime.join("gemma-backend"),
            "google/embeddinggemma-2 (native CPU) [CPU forced by PROCYON_GEMMA_FORCE_CPU]\n",
        )
        .unwrap();
        assert_eq!(
            last_gemma_worker_device(Some(&marker)).unwrap(),
            Some("cpuForced")
        );
    }

    #[test]
    fn disk_usage_dispatch_does_not_require_an_entered_tokio_reactor() {
        let root = tempfile::tempdir().expect("create scan root");
        let service = Arc::new(fm_application::FileManagerService::new(
            fm_transport_dto::RuntimeKindDto::Tauri,
            root.path().join("workspaces"),
            root.path().join("settings"),
        ));
        let request = ScanDiskUsageRequestDto {
            workspace_id: Uuid::new_v4(),
            scan_id: Uuid::new_v4(),
            location: fm_domain::Location::from_native_path(root.path())
                .expect("map scan root")
                .into(),
            expand_root: false,
        };

        tauri::async_runtime::block_on(dispatch_disk_usage_scan(service, request))
            .expect("disk-usage task must complete");
    }

    #[test]
    fn workspace_window_label_is_unique_per_call_and_reduces_to_the_same_canonical_form() {
        let id = Uuid::new_v4();
        let first = workspace_window_label(id);
        let second = workspace_window_label(id);

        assert_ne!(
            first, second,
            "each call must open another window, never dedup"
        );
        assert_eq!(
            canonical_workspace_window_label(&first),
            canonical_workspace_window_label(&second),
            "every window opened for the same workspace must share one remembered frame"
        );
        assert_eq!(
            canonical_workspace_window_label(&first),
            format!("workspace-{id}"),
        );
    }

    #[test]
    fn viewer_payload_accepts_only_bounded_base64url() {
        assert!(validate_viewer_payload("eyJhIjoxfQ").is_ok());
        assert!(validate_viewer_payload("a-b_c").is_ok());
        assert!(validate_viewer_payload("").is_err());
        assert!(validate_viewer_payload("a b").is_err());
        assert!(validate_viewer_payload("a&b=c").is_err());
        assert!(validate_viewer_payload("a/../b").is_err());
        assert!(validate_viewer_payload("%2e").is_err());
        assert!(validate_viewer_payload(&"a".repeat(VIEWER_PAYLOAD_MAX_BYTES + 1)).is_err());
    }

    #[test]
    fn canonical_workspace_window_label_passes_through_a_label_with_no_nonce() {
        assert_eq!(canonical_workspace_window_label("main"), "main");
    }

    fn summary(ephemeral: bool) -> WorkspaceSummaryDto {
        WorkspaceSummaryDto {
            id: Uuid::new_v4(),
            name: "Workspace".to_owned(),
            updated_at: chrono::Utc::now(),
            revision: 0,
            ephemeral,
        }
    }

    #[test]
    fn ephemeral_workspace_ids_keeps_only_ephemeral_summaries() {
        let named = summary(false);
        let ephemeral_one = summary(true);
        let ephemeral_two = summary(true);
        let summaries = vec![named.clone(), ephemeral_one.clone(), ephemeral_two.clone()];

        let restored = ephemeral_workspace_ids(&summaries);

        assert_eq!(restored, vec![ephemeral_one.id, ephemeral_two.id]);
        assert!(!restored.contains(&named.id));
    }

    #[test]
    fn ephemeral_workspace_ids_is_empty_when_every_workspace_is_named() {
        let summaries = vec![summary(false), summary(false)];
        assert!(ephemeral_workspace_ids(&summaries).is_empty());
    }

    #[test]
    fn native_menu_action_callback_forwards_the_id_over_the_subscribed_channel() {
        let received = Arc::new(Mutex::new(Vec::new()));
        let received_by_channel = Arc::clone(&received);
        let channel = Channel::new(move |body| {
            let json = match body {
                InvokeResponseBody::Json(json) => json,
                InvokeResponseBody::Raw(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            };
            received_by_channel
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(json);
            Ok(())
        });

        let callback =
            native_menu_action_callback(Arc::new(move || Some(channel.clone())), Arc::new(|| {}));
        callback("core.preferences".to_owned());

        assert_eq!(
            received.lock().expect("channel lock").as_slice(),
            [r#"{"id":"core.preferences"}"#.to_owned()]
        );
    }

    #[test]
    fn native_menu_action_callback_is_a_no_op_without_a_subscription() {
        // Installing a menu before the frontend subscribes must still succeed silently rather
        // than panicking or erroring - there is simply nowhere to report clicks to yet.
        let callback = native_menu_action_callback(Arc::new(|| None), Arc::new(|| {}));
        callback("core.copy".to_owned());
    }

    #[test]
    fn native_menu_reload_is_handled_by_the_host_without_frontend_subscription() {
        let reloads = Arc::new(Mutex::new(0));
        let reloads_for_callback = Arc::clone(&reloads);
        let callback = native_menu_action_callback(
            Arc::new(|| None),
            Arc::new(move || {
                *reloads_for_callback.lock().expect("reload lock") += 1;
            }),
        );

        callback(RELOAD_WEBVIEW_MENU_ID.to_owned());

        assert_eq!(*reloads.lock().expect("reload lock"), 1);
    }

    #[test]
    fn native_drag_paths_require_a_non_empty_selection() {
        assert!(matches!(
            native_drag_paths(Vec::new()),
            Err(NativeDragError::EmptySelection)
        ));
    }

    #[test]
    fn native_drag_paths_reject_non_local_locations() {
        let error = native_drag_paths(vec![LocationDto {
            provider_id: "archive".to_owned(),
            uri: "archive://local/example.zip!/report.txt".to_owned(),
        }])
        .expect_err("archive entries are not native OS files");

        assert!(matches!(error, NativeDragError::InvalidLocation { .. }));
    }

    #[test]
    fn platform_context_menu_paths_require_a_non_empty_local_selection() {
        assert!(matches!(
            platform_context_menu_paths(Vec::new()),
            Err(PlatformContextMenuError::EmptySelection)
        ));
        assert!(matches!(
            platform_context_menu_paths(vec![LocationDto {
                provider_id: "archive".to_owned(),
                uri: "archive://local/example.zip!/report.txt".to_owned(),
            }]),
            Err(PlatformContextMenuError::InvalidLocation { .. })
        ));
    }

    #[test]
    fn native_drag_paths_preserve_awkward_native_paths() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("quotes ' and café.txt");
        let location = fm_domain::Location::from_native_path(&path).expect("local location");

        assert_eq!(
            native_drag_paths(vec![location.into()]).expect("native path"),
            vec![path]
        );
    }

    #[test]
    fn native_drag_locations_preserve_awkward_native_paths() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("quotes ' and café.txt");

        let locations = native_drag_locations(vec![path.clone()]).expect("local location");
        let round_trip = fm_domain::Location::from(
            locations
                .into_iter()
                .next()
                .expect("one converted location"),
        )
        .to_native_path()
        .expect("native path");

        assert_eq!(round_trip, path);
    }
}

// Face recognition (task 0427): the same shapes as the `/api/v1/faces` routes.

service_command! {
    [async result] get_faces_component() -> fm_transport_dto::FacesComponentStatusDto = faces_status();
}

service_command! {
    [async result] remove_faces_component() -> fm_transport_dto::RemoveFacesResponseDto = remove_faces();
}

service_command! {
    [async result] enable_faces(request: fm_transport_dto::EnableFacesRequestDto) -> fm_transport_dto::FacesComponentStatusDto;
}

service_command! {
    [async result] install_faces() -> fm_transport_dto::FacesComponentStatusDto;
}

service_command! {
    [async result] list_face_clusters(request: fm_transport_dto::ListFaceClustersRequestDto) -> fm_transport_dto::FaceClusterPageDto = face_clusters(request);
}

service_command! {
    [async result] name_face_cluster(request: fm_transport_dto::NameFaceClusterRequestDto) -> ();
}

service_command! {
    [async result] merge_face_clusters(request: fm_transport_dto::MergeFaceClustersRequestDto) -> ();
}

service_command! {
    [async result] split_face_cluster(request: fm_transport_dto::SplitFaceClusterRequestDto) -> fm_transport_dto::SplitFaceClusterResponseDto;
}

service_command! {
    [async result] reject_faces(request: fm_transport_dto::RejectFacesRequestDto) -> fm_transport_dto::RejectFacesResponseDto;
}

service_command! {
    [async result] search_photos_of_person(request: fm_transport_dto::PhotoSearchRequestDto) -> fm_transport_dto::PhotoSearchResponseDto;
}

service_command! {
    [async result] get_face_detail(face_id: String) -> fm_transport_dto::FaceDetailDto = face_detail(&face_id);
}

service_command! {
    [async result] get_face_crop(face_id: String, edge: Option<u32>) -> Vec<u8> = face_crop(&face_id, edge);
}
