//! Tauri commands: thin wrappers over `FileManagerService`, mirroring the
//! semantic REST API rather than reproducing HTTP concepts (spec §11).
//!
use crate::command_failure::CommandFailure;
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
    ActionResultDto, ApplicationErrorDto, ApplySyncPlanRequestDto, ApplySyncPlanResponseDto,
    ArchiveCredentialRequestDto, ArchiveEditDto, ArchiveSummaryRequestDto,
    ArchiveSummaryResponseDto, AttachSemanticVocabularyRequestDto,
    BeginOneDriveAuthorizationResponseDto, CalculateFolderSizeRequestDto,
    CalculateFolderSizeResponseDto, CancelSemanticOcrRemediationRequestDto,
    CheckpointSemanticModelMigrationRequestDto, ChecksumFileDto, ChecksumPageDto,
    ComparisonPageDto, CompleteSemanticModelMigrationRequestDto,
    ConfirmSemanticEnrolmentRequestDto, ConfirmSemanticExclusionRequestDto,
    ConfirmSemanticIndexRemovalRequestDto, ConfirmSemanticModelMigrationRequestDto, ConnectionDto,
    ConnectionStateDto, CreateConnectionRequestDto, CreateSemanticIndexRemovalPlanRequestDto,
    CreateSemanticInstallationOfferRequestDto, CreateWorkspaceRequestDto,
    DeleteLlmProfileRequestDto, DeleteSemanticVocabularyImpactDto,
    DeleteSemanticVocabularyRequestDto, DiagnosticErrorDto, DiagnosticsDto, DirectorySnapshotDto,
    DiscoverApplicationUninstallCandidatesRequestDto,
    DiscoverApplicationUninstallCandidatesResponseDto, DocumentSummaryDto,
    DocumentSummaryPreviewDto, DocxPreviewSessionRequestDto, DuplicatePageDto, EntryMetadataDto,
    EntryMetadataRequest, EntrySummaryDto, ExportSemanticVocabularyResponseDto, FinderTagsDto,
    GenerateDocumentSummaryRequestDto, GenerateSyncPlanRequestDto, GetDocumentSummaryRequestDto,
    GetFileGitHistoryRequestDto, GetFileGitHistoryResponseDto, GetGitRepositoryRequestDto,
    GetGitRepositoryResponseDto, GetSemanticFolderStatusRequestDto, HostKeyProbeDto,
    ImportSemanticLocalModelRequestDto, ImportSemanticVocabularyRequestDto,
    InspectSemanticJsonlRequestDto, InstallSemanticWorkerPatchRequestDto, InvokeActionRequestDto,
    LinkOptionsDto, LinkOptionsRequestDto, ListDirectoryChildrenRequest, ListDirectoryRequest,
    LlmEndpointLocalityDto, LlmModelLimitsDto, LlmProfileDto, LlmProfileExportDto,
    LlmProfilePresetDto, LlmProfileTestResultDto, LlmRoleDto, LlmRolesDto, LocationDto,
    MoveSemanticDataRequestDto, NavigateRequest, OneDriveAuthorizationAttemptDto,
    OpenDocxPreviewRequestDto, OpenDocxPreviewResponseDto, OpenPptxPreviewRequestDto,
    OpenPptxPreviewResponseDto, OpenStructuredViewRequestDto, OpenStructuredViewResponseDto,
    OperationDto, OperationQueueStatusDto, PlanSemanticExclusionRequestDto,
    PlanSemanticModelMigrationRequestDto, PluginDescriptorDto, PluginLogEntryDto, PluginStatusDto,
    PptxPreviewSessionRequestDto, PreviewDocumentSummaryRequestDto,
    PreviewSemanticEnrolmentRequestDto, ReadDocxPreviewResourceRequestDto,
    ReadDocxPreviewResourceResponseDto, ReadFileRangeRequestDto, ReadFileRangeResponseDto,
    ReadPptxPreviewPdfRequestDto, ReadStructuredJsonWindowRequestDto,
    ReadStructuredJsonWindowResponseDto, ReadStructuredRowsRequestDto,
    ReadStructuredRowsResponseDto, RemoveApplicationDockIconRequestDto,
    RemoveApplicationDockIconResponseDto, RenderChecksumFileRequestDto,
    ResolveArchiveEditRequestDto, ResolveOperationConflictRequestDto,
    ResumeSemanticCleanupRequestDto, ReviewConceptCandidateRequestDto, RuntimeCapabilitiesDto,
    SaveChecksumFileRequestDto, SaveChecksumFileResponseDto, SaveLlmProfileRequestDto,
    SaveLlmRoleRequestDto, ScanDiskUsageRequestDto, SearchInFileRequestDto,
    SearchInFileResponseDto, SearchStructuredRowsRequestDto, SearchStructuredRowsResponseDto,
    SemanticComponentCapabilitiesDto, SemanticComponentErrorDto, SemanticComponentStatusDto,
    SemanticDataMoveReceiptDto, SemanticEnrolmentPreviewDto, SemanticExclusionPlanDto,
    SemanticFolderStatusDto, SemanticIndexRemovalPlanDto, SemanticIndexRemovalReceiptDto,
    SemanticInstallReceiptDto, SemanticInstallationOfferDto, SemanticJsonlInspectionDto,
    SemanticLibraryCapabilitiesDto, SemanticLibraryErrorDto, SemanticLibraryRevisionRequestDto,
    SemanticLibraryStatusDto, SemanticModelMigrationPlanDto, SemanticModelMigrationProgressDto,
    SemanticModelProfileDto, SemanticModelSelectionDto, SemanticOcrErrorDto, SemanticOcrJobDto,
    SemanticOcrStatusDto, SemanticUninstallReceiptDto, SemanticVocabularyDto,
    SemanticWorkerPatchResponseDto, SetPaneActivityRequest, SetSemanticOcrConsentRequestDto,
    SetSemanticOcrReplaceOriginalRequestDto, SettingsDto, SpotlightCommentDto,
    StartChecksumRequestDto, StartChecksumResponseDto, StartComparisonRequestDto,
    StartComparisonResponseDto, StartDuplicateScanRequestDto, StartDuplicateScanResponseDto,
    StartOperationRequestDto, StartSearchRequestDto, StartSearchResponseDto,
    StartSemanticOcrRemediationRequestDto, StructuredViewSessionRequestDto,
    StructuredViewStatusDto, SwitchGitBranchRequestDto, SwitchGitBranchResponseDto, SyncPlanDto,
    UninstallSemanticComponentsRequestDto, UpdateConnectionRequestDto, UpdateGemmaMediaRequestDto,
    UpdateSemanticEligibilityOverridesRequestDto, UpdateSemanticRootWorkspacesRequestDto,
    UpdateStructuredViewRequestDto, VerificationReportDto, VerifyChecksumFileRequestDto,
    VocabularyIdRequestDto, WorkspaceCommandDto, WorkspaceDto, WorkspaceSummaryDto,
};

#[cfg(target_os = "windows")]
use std::any::Any;

use crate::{
    AppState,
    event_stream::EventSubscriptionRegistry,
    native_menu::NativeMenuActionChannel,
    terminal::{TerminalError, TerminalEvent, TerminalRegistry},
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
    registry
        .open(
            &state.service,
            &location_uri,
            native_path.as_deref(),
            portable_pty::PtySize {
                rows,
                cols: columns,
                pixel_width: 0,
                pixel_height: 0,
            },
            shell_integration,
            channel,
        )
        .await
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
        .resize(
            &session_id,
            portable_pty::PtySize {
                rows,
                cols: columns,
                pixel_width: 0,
                pixel_height: 0,
            },
        )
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

/// Caches an archive password for the lifetime of this desktop backend session.
#[tauri::command]
pub(crate) fn cache_archive_password(
    state: State<'_, AppState>,
    request: ArchiveCredentialRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cache_archive_password(request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists nested archives with changes that are not yet written back to their container.
#[tauri::command]
pub(crate) fn list_archive_edits(state: State<'_, AppState>) -> Vec<ArchiveEditDto> {
    state.service.archive_edits()
}

/// Writes a nested archive's pending changes into its container, or discards them.
#[tauri::command]
pub(crate) async fn resolve_archive_edit(
    state: State<'_, AppState>,
    request: ResolveArchiveEditRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .resolve_archive_edit(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

#[tauri::command]
pub(crate) async fn list_semantic_vocabularies(
    state: State<'_, AppState>,
) -> Result<Vec<SemanticVocabularyDto>, ApplicationErrorDto> {
    state
        .service
        .list_semantic_vocabularies(&desktop_semantic_access())
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn import_semantic_vocabulary(
    state: State<'_, AppState>,
    request: ImportSemanticVocabularyRequestDto,
) -> Result<SemanticVocabularyDto, ApplicationErrorDto> {
    state
        .service
        .import_semantic_vocabulary(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn export_semantic_vocabulary(
    state: State<'_, AppState>,
    request: VocabularyIdRequestDto,
) -> Result<ExportSemanticVocabularyResponseDto, ApplicationErrorDto> {
    state
        .service
        .export_semantic_vocabulary(&desktop_semantic_access(), &request.vocabulary_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn attach_semantic_vocabulary(
    state: State<'_, AppState>,
    request: AttachSemanticVocabularyRequestDto,
) -> Result<SemanticVocabularyDto, ApplicationErrorDto> {
    state
        .service
        .attach_semantic_vocabulary(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn review_semantic_concept_candidate(
    state: State<'_, AppState>,
    request: ReviewConceptCandidateRequestDto,
) -> Result<SemanticVocabularyDto, ApplicationErrorDto> {
    state
        .service
        .review_semantic_concept_candidate(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn delete_semantic_vocabulary(
    state: State<'_, AppState>,
    request: DeleteSemanticVocabularyRequestDto,
) -> Result<DeleteSemanticVocabularyImpactDto, ApplicationErrorDto> {
    state
        .service
        .delete_semantic_vocabulary(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns the current user's home directory as a native path, for expanding a leading `~`
/// typed into an address bar.
#[tauri::command]
pub(crate) fn get_home_directory(state: State<'_, AppState>) -> Option<String> {
    state.service.home_directory()
}

/// Expands a leading `%NAME%` environment reference typed into an address bar.
#[tauri::command]
pub(crate) fn expand_environment_path(state: State<'_, AppState>, path: String) -> String {
    state.service.expand_environment_path(&path)
}

/// Returns the same native PNG bytes as `GET /api/v1/icons`.
#[tauri::command]
pub(crate) fn get_file_icon(
    state: State<'_, AppState>,
    uri: String,
) -> Result<Vec<u8>, ApplicationErrorDto> {
    state
        .service
        .file_icon(&uri)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns the same thumbnail bytes as `GET /api/v1/thumbnails` (JPEG, or PNG for icons)
/// (task 0134). `size` must be `"small"`, `"medium"` or `"large"`.
#[tauri::command]
pub(crate) async fn get_thumbnail(
    state: State<'_, AppState>,
    uri: String,
    size: String,
) -> Result<Vec<u8>, ApplicationErrorDto> {
    state
        .service
        .thumbnail(&uri, &size)
        .await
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

/// Returns the same Finder tags as `GET /api/v1/finder-tags` (task 0136).
#[tauri::command]
pub(crate) fn get_finder_tags(
    state: State<'_, AppState>,
    uri: String,
) -> Result<FinderTagsDto, ApplicationErrorDto> {
    state
        .service
        .finder_tags(&uri)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Replaces Finder tags, same as `PUT /api/v1/finder-tags` (task 0136).
#[tauri::command]
pub(crate) fn set_finder_tags(
    state: State<'_, AppState>,
    uri: String,
    request: FinderTagsDto,
) -> Result<FinderTagsDto, ApplicationErrorDto> {
    state
        .service
        .set_finder_tags(&uri, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns the same Spotlight comment as `GET /api/v1/spotlight-comment`
/// (task 0136).
#[tauri::command]
pub(crate) fn get_spotlight_comment(
    state: State<'_, AppState>,
    uri: String,
) -> Result<SpotlightCommentDto, ApplicationErrorDto> {
    state
        .service
        .spotlight_comment(&uri)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Sets or clears the Spotlight comment, same as `PUT /api/v1/spotlight-comment`
/// (task 0136).
#[tauri::command]
pub(crate) fn set_spotlight_comment(
    state: State<'_, AppState>,
    uri: String,
    request: SpotlightCommentDto,
) -> Result<SpotlightCommentDto, ApplicationErrorDto> {
    state
        .service
        .set_spotlight_comment(&uri, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns the same settings document as `GET /api/v1/settings`.
#[tauri::command]
pub(crate) fn get_settings(state: State<'_, AppState>) -> SettingsDto {
    state.service.get_settings()
}

/// Where each configured MCP server stands (task 0370).
#[tauri::command]
pub(crate) fn mcp_server_status(
    state: State<'_, AppState>,
) -> Vec<fm_transport_dto::McpServerStatusDto> {
    state.service.mcp_server_status()
}

/// Keeps a secret value of an MCP server in the credential store and returns its reference; the
/// value is never returned (task 0370).
#[tauri::command]
pub(crate) async fn store_mcp_secret(
    state: State<'_, AppState>,
    request: fm_transport_dto::StoreMcpSecretRequestDto,
) -> Result<fm_transport_dto::McpSecretDto, ApplicationErrorDto> {
    state
        .service
        .store_mcp_secret(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Refreshes a directory through the same application service as Axum.
#[tauri::command]
pub(crate) async fn refresh_directory(
    state: State<'_, AppState>,
    request: ListDirectoryRequest,
) -> Result<DirectorySnapshotDto, ApplicationErrorDto> {
    state
        .service
        .refresh_directory(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists the immediate child directories of a location through the same application service as
/// Axum, for the directory-tree sidebar (task 0139).
#[tauri::command]
pub(crate) async fn list_directory_children(
    state: State<'_, AppState>,
    request: ListDirectoryChildrenRequest,
) -> Result<Vec<EntrySummaryDto>, ApplicationErrorDto> {
    state
        .service
        .list_directory_children(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Navigates a pane through the same application service as Axum.
#[tauri::command]
pub(crate) async fn navigate_pane(
    state: State<'_, AppState>,
    request: NavigateRequest,
) -> Result<DirectorySnapshotDto, ApplicationErrorDto> {
    state
        .service
        .navigate_pane(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Marks a pane's foreground/background state through the same application
/// service as Axum (task 0109).
#[tauri::command]
pub(crate) async fn set_pane_activity(
    state: State<'_, AppState>,
    request: SetPaneActivityRequest,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .set_pane_activity(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads one bounded byte range from a file through the same application
/// service as Axum, for the in-app large file viewer (task 0088).
#[tauri::command]
pub(crate) async fn read_file_range(
    state: State<'_, AppState>,
    request: ReadFileRangeRequestDto,
) -> Result<ReadFileRangeResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_file_range(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn open_docx_preview(
    state: State<'_, AppState>,
    request: OpenDocxPreviewRequestDto,
) -> Result<OpenDocxPreviewResponseDto, ApplicationErrorDto> {
    state
        .service
        .open_docx_preview(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn read_docx_preview_resource(
    state: State<'_, AppState>,
    request: ReadDocxPreviewResourceRequestDto,
) -> Result<ReadDocxPreviewResourceResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_docx_preview_resource(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn close_docx_preview(
    state: State<'_, AppState>,
    request: DocxPreviewSessionRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .close_docx_preview(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn open_pptx_preview(
    state: State<'_, AppState>,
    request: OpenPptxPreviewRequestDto,
) -> Result<OpenPptxPreviewResponseDto, ApplicationErrorDto> {
    state
        .service
        .open_pptx_preview(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn read_pptx_preview_pdf(
    state: State<'_, AppState>,
    request: ReadPptxPreviewPdfRequestDto,
) -> Result<ReadFileRangeResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_pptx_preview_pdf(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn close_pptx_preview(
    state: State<'_, AppState>,
    request: PptxPreviewSessionRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .close_pptx_preview(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn open_structured_view(
    state: State<'_, AppState>,
    request: OpenStructuredViewRequestDto,
) -> Result<OpenStructuredViewResponseDto, ApplicationErrorDto> {
    state
        .service
        .open_structured_view(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn structured_view_status(
    state: State<'_, AppState>,
    request: StructuredViewSessionRequestDto,
) -> Result<StructuredViewStatusDto, ApplicationErrorDto> {
    state
        .service
        .structured_view_status(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn update_structured_view(
    state: State<'_, AppState>,
    request: UpdateStructuredViewRequestDto,
) -> Result<OpenStructuredViewResponseDto, ApplicationErrorDto> {
    state
        .service
        .update_structured_view(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn read_structured_rows(
    state: State<'_, AppState>,
    request: ReadStructuredRowsRequestDto,
) -> Result<ReadStructuredRowsResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_structured_rows(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn read_structured_json_window(
    state: State<'_, AppState>,
    request: ReadStructuredJsonWindowRequestDto,
) -> Result<ReadStructuredJsonWindowResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_structured_json_window(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn search_structured_rows(
    state: State<'_, AppState>,
    request: SearchStructuredRowsRequestDto,
) -> Result<SearchStructuredRowsResponseDto, ApplicationErrorDto> {
    state
        .service
        .search_structured_rows(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn close_structured_view(
    state: State<'_, AppState>,
    request: StructuredViewSessionRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .close_structured_view(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn open_sqlite_view(
    state: State<'_, AppState>,
    request: fm_transport_dto::OpenSqliteViewRequestDto,
) -> Result<fm_transport_dto::OpenSqliteViewResponseDto, ApplicationErrorDto> {
    state
        .service
        .open_sqlite_view(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn query_sqlite_view(
    state: State<'_, AppState>,
    request: fm_transport_dto::QuerySqliteViewRequestDto,
) -> Result<fm_transport_dto::QuerySqliteViewResponseDto, ApplicationErrorDto> {
    state
        .service
        .query_sqlite_view(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn close_sqlite_view(
    state: State<'_, AppState>,
    request: fm_transport_dto::SqliteViewSessionRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .close_sqlite_view(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn load_editable_file(
    state: State<'_, AppState>,
    request: fm_transport_dto::LoadEditableFileRequestDto,
) -> Result<fm_transport_dto::LoadEditableFileResponseDto, ApplicationErrorDto> {
    state
        .service
        .load_editable_file(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn save_editable_file(
    state: State<'_, AppState>,
    request: fm_transport_dto::SaveEditableFileRequestDto,
) -> Result<fm_transport_dto::SaveEditableFileResponseDto, ApplicationErrorDto> {
    state
        .service
        .save_editable_file(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Searches a file's content through the same application service as Axum,
/// for the in-app large file viewer (task 0088).
#[tauri::command]
pub(crate) async fn search_in_file(
    state: State<'_, AppState>,
    request: SearchInFileRequestDto,
) -> Result<SearchInFileResponseDto, ApplicationErrorDto> {
    state
        .service
        .search_in_file(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Recursively sums a directory's total size through the same application service as Axum
/// (task 0071's Total Commander-style folder-size key).
#[tauri::command]
pub(crate) async fn calculate_folder_size(
    state: State<'_, AppState>,
    request: CalculateFolderSizeRequestDto,
) -> Result<CalculateFolderSizeResponseDto, ApplicationErrorDto> {
    state
        .service
        .calculate_folder_size(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Computes an archive summary through the same application service as Axum.
#[tauri::command]
pub(crate) async fn archive_summary(
    state: State<'_, AppState>,
    request: ArchiveSummaryRequestDto,
) -> Result<ArchiveSummaryResponseDto, ApplicationErrorDto> {
    state
        .service
        .archive_summary(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Switches a working tree to a local branch (task 0331).
#[tauri::command]
pub(crate) async fn switch_git_branch(
    state: State<'_, AppState>,
    request: SwitchGitBranchRequestDto,
) -> Result<SwitchGitBranchResponseDto, ApplicationErrorDto> {
    state
        .service
        .switch_git_branch(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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
    tauri::WebviewWindowBuilder::from_config(app, &config)?.build()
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
    let source = app.state::<crate::window_session::WindowSession>().latest();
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

/// Writes an ephemeral (per-window) workspace's current tabs/panes/layout back into
/// `target_workspace_id`, or - if omitted - the named workspace it was forked from, creating
/// one if it was seeded from the hardcoded default and has no source yet - identical in effect
/// to `WorkspaceService::resync` (ephemeral per-window workspaces spec follow-up). Returns the
/// target named workspace, not the ephemeral one.
#[tauri::command]
pub(crate) async fn resync_workspace(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    target_workspace_id: Option<Uuid>,
) -> Result<WorkspaceDto, ApplicationErrorDto> {
    state
        .service
        .resync_workspace(workspace_id, target_workspace_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists every stored workspace as a lightweight summary, identical in shape
/// to `GET /api/v1/workspaces`.
#[tauri::command]
pub(crate) async fn list_workspaces(
    state: State<'_, AppState>,
) -> Result<Vec<WorkspaceSummaryDto>, ApplicationErrorDto> {
    state
        .service
        .list_workspaces()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Creates and persists a new workspace, identical in shape to
/// `POST /api/v1/workspaces`.
#[tauri::command]
pub(crate) async fn create_workspace(
    state: State<'_, AppState>,
    request: CreateWorkspaceRequestDto,
) -> Result<WorkspaceDto, ApplicationErrorDto> {
    state
        .service
        .create_workspace(request.name)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Loads a single workspace by id, identical in shape to
/// `GET /api/v1/workspaces/{workspaceId}`.
#[tauri::command]
pub(crate) async fn get_workspace(
    state: State<'_, AppState>,
    workspace_id: Uuid,
) -> Result<WorkspaceDto, ApplicationErrorDto> {
    state
        .service
        .get_workspace(workspace_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes a workspace, identical in shape to
/// `DELETE /api/v1/workspaces/{workspaceId}`.
#[tauri::command]
pub(crate) async fn delete_workspace(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    expected_revision: Option<u64>,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_workspace(workspace_id, expected_revision)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Applies a workspace command, identical in shape to
/// `POST /api/v1/workspaces/{workspaceId}/commands`.
#[tauri::command]
pub(crate) async fn apply_workspace_command(
    state: State<'_, AppState>,
    command: WorkspaceCommandDto,
) -> Result<WorkspaceDto, ApplicationErrorDto> {
    state
        .service
        .apply_workspace_command(command)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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
/// Resolves a symbolic link to its target, same as `POST /api/v1/link-target`.
#[tauri::command]
pub(crate) async fn resolve_link_target(
    state: State<'_, AppState>,
    request: fm_transport_dto::ResolveLinkTargetRequestDto,
) -> Result<fm_transport_dto::EntrySummaryDto, ApplicationErrorDto> {
    state
        .service
        .resolve_link_target(request)
        .await
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
/// Lists a planned transfer's sources that already exist in the destination, same as
/// `POST /api/v1/operations/transfer-conflicts` (task 0062).
#[tauri::command]
pub(crate) async fn find_transfer_conflicts(
    state: State<'_, AppState>,
    request: fm_transport_dto::TransferConflictsRequestDto,
) -> Result<fm_transport_dto::TransferConflictsDto, ApplicationErrorDto> {
    state
        .service
        .transfer_conflicts(request)
        .await
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
/// Lists link kinds for a target/destination pair, same as `POST /api/v1/link-options` (task 0168).
#[tauri::command]
pub(crate) async fn get_link_options(
    state: State<'_, AppState>,
    request: LinkOptionsRequestDto,
) -> Result<LinkOptionsDto, ApplicationErrorDto> {
    state
        .service
        .link_options(request)
        .await
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
/// Lists interrupted transfers, same as `GET /api/v1/operations/interrupted` (task 0300).
#[tauri::command]
pub(crate) async fn list_interrupted_transfers(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::InterruptedTransfersDto, ApplicationErrorDto> {
    Ok(state.service.list_interrupted_transfers().await)
}
/// Restarts an interrupted transfer, same as `POST /api/v1/operations/interrupted/{id}/restart`.
#[tauri::command]
pub(crate) async fn restart_interrupted_transfer(
    state: State<'_, AppState>,
    operation_id: String,
    resume: Option<bool>,
) -> Result<OperationDto, ApplicationErrorDto> {
    state
        .service
        .restart_interrupted_transfer(&operation_id, resume.unwrap_or(false))
        .await
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
/// Discards an interrupted transfer, same as `POST /api/v1/operations/interrupted/{id}/discard`.
#[tauri::command]
pub(crate) async fn discard_interrupted_transfer(
    state: State<'_, AppState>,
    operation_id: String,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .discard_interrupted_transfer(&operation_id)
        .await
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
/// Lists operation snapshots through the shared service.
#[tauri::command]
pub(crate) fn list_operations(state: State<'_, AppState>) -> Vec<OperationDto> {
    state.service.list_operations()
}
/// Gets one operation through the shared service.
#[tauri::command]
pub(crate) fn get_operation(
    state: State<'_, AppState>,
    operation_id: Uuid,
) -> Result<OperationDto, ApplicationErrorDto> {
    state
        .service
        .get_operation(OperationId::from(operation_id))
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}
macro_rules! operation_command {
    ($name:ident) => {
        #[doc = "Applies an operation lifecycle command through the shared service."]
        #[tauri::command]
        pub(crate) fn $name(
            state: State<'_, AppState>,
            operation_id: Uuid,
        ) -> Result<(), ApplicationErrorDto> {
            state
                .service
                .$name(OperationId::from(operation_id))
                .map_err(|e| e.into_dto(Uuid::new_v4()))
        }
    };
}
operation_command!(cancel_operation);
operation_command!(pause_operation);
operation_command!(resume_operation);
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
/// Resolves a pending operation conflict through the shared service.
#[tauri::command]
pub(crate) fn resolve_operation_conflict(
    state: State<'_, AppState>,
    operation_id: Uuid,
    request: ResolveOperationConflictRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .resolve_operation_conflict(OperationId::from(operation_id), request)
        .map_err(|e| e.into_dto(Uuid::new_v4()))
}

/// Lists the registered actions through the same service method as REST.
#[tauri::command]
pub(crate) fn list_actions(state: State<'_, AppState>) -> Vec<ActionDescriptorDto> {
    state.service.list_actions()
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

/// Lists "New file from template" entries across app, folder and plugin sources (task 0312).
#[tauri::command]
pub(crate) fn list_file_templates(
    state: State<'_, AppState>,
) -> Vec<fm_transport_dto::FileTemplateEntryDto> {
    state.service.list_file_templates()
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

/// Starts an empty chat conversation in a workspace.
#[tauri::command]
pub(crate) fn create_chat_conversation(
    state: State<'_, AppState>,
    workspace_id: Uuid,
) -> Result<fm_transport_dto::ChatConversationDto, ApplicationErrorDto> {
    state
        .service
        .create_chat_conversation(workspace_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Loads one chat conversation with its messages.
#[tauri::command]
pub(crate) fn get_chat_conversation(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    conversation_id: Uuid,
) -> Result<fm_transport_dto::ChatConversationDto, ApplicationErrorDto> {
    state
        .service
        .get_chat_conversation(workspace_id, conversation_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Renames a chat conversation.
#[tauri::command]
pub(crate) fn rename_chat_conversation(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    conversation_id: Uuid,
    request: fm_transport_dto::RenameChatConversationRequestDto,
) -> Result<fm_transport_dto::ChatConversationDto, ApplicationErrorDto> {
    state
        .service
        .rename_chat_conversation(workspace_id, conversation_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Starts a new chat conversation with the first messages of another (task 0359).
#[tauri::command]
pub(crate) fn fork_chat_conversation(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    conversation_id: Uuid,
    request: fm_transport_dto::ForkChatConversationRequestDto,
) -> Result<fm_transport_dto::ChatConversationDto, ApplicationErrorDto> {
    state
        .service
        .fork_chat_conversation(workspace_id, conversation_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Drops the messages of a chat conversation from a point on, in place ("rewind").
#[tauri::command]
pub(crate) fn rewind_chat_conversation(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    conversation_id: Uuid,
    request: fm_transport_dto::RewindChatConversationRequestDto,
) -> Result<fm_transport_dto::ChatConversationDto, ApplicationErrorDto> {
    state
        .service
        .rewind_chat_conversation(workspace_id, conversation_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists the turns of a chat conversation or terminal session that changed files (task 0397).
#[tauri::command]
pub(crate) fn list_agent_checkpoints(
    state: State<'_, AppState>,
    key: String,
) -> Vec<fm_transport_dto::AgentCheckpointDto> {
    state.service.list_agent_checkpoints(&key)
}

/// Ranks the agent's tools by how often their calls fail, are repaired or repeat (task 0408).
#[tauri::command]
pub(crate) fn get_agent_friction(
    state: State<'_, AppState>,
) -> fm_transport_dto::AgentFrictionReportDto {
    state.service.agent_friction_report()
}

/// Lists the lessons the assistants learned (task 0410).
#[tauri::command]
pub(crate) async fn list_agent_lessons(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::AgentLessonsDto, ApplicationErrorDto> {
    state
        .service
        .agent_lessons()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// "Remember this": an active lesson in the person's own words (task 0410).
#[tauri::command]
pub(crate) async fn remember_agent_lesson(
    state: State<'_, AppState>,
    request: fm_transport_dto::RememberAgentLessonRequestDto,
) -> Result<fm_transport_dto::AgentLessonDto, ApplicationErrorDto> {
    state
        .service
        .remember_agent_lesson(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Activates or retires one lesson (task 0410).
#[tauri::command]
pub(crate) async fn set_agent_lesson_status(
    state: State<'_, AppState>,
    id: String,
    request: fm_transport_dto::SetAgentLessonStatusRequestDto,
) -> Result<fm_transport_dto::AgentLessonDto, ApplicationErrorDto> {
    state
        .service
        .set_agent_lesson_status(&id, request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes one lesson's note (task 0410).
#[tauri::command]
pub(crate) async fn delete_agent_lesson(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_agent_lesson(&id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Puts back the files an agent changed, from a turn on (task 0397).
#[tauri::command]
pub(crate) async fn rewind_agent_files(
    state: State<'_, AppState>,
    request: fm_transport_dto::RewindAgentFilesRequestDto,
) -> Result<fm_transport_dto::AgentRewindReportDto, ApplicationErrorDto> {
    state
        .service
        .rewind_agent_files(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes a chat conversation and everything saved in it.
#[tauri::command]
pub(crate) fn delete_chat_conversation(
    state: State<'_, AppState>,
    workspace_id: Uuid,
    conversation_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_chat_conversation(workspace_id, conversation_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Answers one terminal assistance question (task 0333, phase 1). The result is text; the command
/// it may contain is only inserted at the prompt by the person, never run.
#[tauri::command]
pub(crate) async fn terminal_assist(
    state: State<'_, AppState>,
    request: fm_transport_dto::TerminalAssistRequestDto,
) -> Result<fm_transport_dto::TerminalAssistReplyDto, fm_transport_dto::ChatFailureDto> {
    state
        .service
        .terminal_assist(&desktop_semantic_access(), with_local_shell(request))
        .await
}

/// A local folder's assistant request names the shell its terminal starts (task 0333), since the
/// terminal knows it and the request does not carry it. A remote shell stays `unknown`.
fn with_local_shell(
    mut request: fm_transport_dto::TerminalAssistRequestDto,
) -> fm_transport_dto::TerminalAssistRequestDto {
    if request.shell.is_none() && request.working_directory.starts_with("file:") {
        request.shell = Some(crate::terminal::default_shell_name());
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
    crate::shell_history::read_history(&crate::terminal::default_shell_name())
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

/// Deletes a saved terminal assistant session (task 0359).
#[tauri::command]
pub(crate) fn terminal_assist_delete_saved(state: State<'_, AppState>, saved_id: String) -> bool {
    state.service.terminal_assist_delete_saved(&saved_id)
}

/// The questions of a terminal tab's assistant session, oldest first (task 0359).
#[tauri::command]
pub(crate) fn terminal_assist_questions(
    state: State<'_, AppState>,
    session_id: String,
) -> Vec<String> {
    state.service.terminal_assist_questions(&session_id)
}

/// Starts a tab session with the history before one question of another (task 0359).
#[tauri::command]
pub(crate) fn terminal_assist_fork(
    state: State<'_, AppState>,
    session_id: String,
    question: u32,
    into: String,
) -> Option<String> {
    state
        .service
        .terminal_assist_fork(&session_id, question, &into)
}

/// The saved terminal assistant sessions, most recent first (task 0354).
#[tauri::command]
pub(crate) fn terminal_assist_saved_sessions(
    state: State<'_, AppState>,
) -> Vec<fm_transport_dto::TerminalSavedSessionDto> {
    state.service.terminal_assist_saved_sessions()
}

/// Continues a saved session in a tab's assistant session (task 0354).
#[tauri::command]
pub(crate) fn terminal_assist_resume(
    state: State<'_, AppState>,
    saved_id: String,
    session_id: String,
) -> Option<fm_transport_dto::TerminalSavedSessionDto> {
    state.service.terminal_assist_resume(&saved_id, &session_id)
}

/// Gives a terminal tab's running assistant request a message sent meanwhile (task 0355).
#[tauri::command]
pub(crate) fn terminal_assist_steer(
    state: State<'_, AppState>,
    session_id: String,
    text: String,
) -> bool {
    state.service.terminal_assist_steer(&session_id, &text)
}

/// Takes back a message sent to a terminal tab's running assistant request, before it was read
/// (task 0355).
#[tauri::command]
pub(crate) fn terminal_assist_withdraw(
    state: State<'_, AppState>,
    session_id: String,
    text: String,
) -> bool {
    state.service.terminal_assist_withdraw(&session_id, &text)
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

/// Replaces a terminal session's conversation with a summary (`/compact`, task 0343).
#[tauri::command]
pub(crate) async fn terminal_assist_compact(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), fm_transport_dto::ChatFailureDto> {
    state.service.terminal_assist_compact(&session_id).await
}

/// Where notes live, whether that folder exists, and what setup suggests (task 0337).
#[tauri::command]
pub(crate) async fn get_notes_setup(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::NotesSetupDto, ApplicationErrorDto> {
    Ok(state.service.notes_setup().await)
}

/// Stores an existing folder as the notes folder (task 0337).
#[tauri::command]
pub(crate) async fn set_notes_root(
    state: State<'_, AppState>,
    request: fm_transport_dto::SetNotesRootRequestDto,
) -> Result<fm_transport_dto::NotesSetupDto, ApplicationErrorDto> {
    state
        .service
        .set_notes_root(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Searches the notes folder, semantically when it is indexed (task 0337).
#[tauri::command]
pub(crate) async fn search_notes(
    state: State<'_, AppState>,
    request: fm_transport_dto::SearchNotesRequestDto,
) -> Result<fm_transport_dto::NotesSearchResultDto, ApplicationErrorDto> {
    state
        .service
        .search_notes(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads one note inside the notes folder (task 0337).
#[tauri::command]
pub(crate) async fn read_note(
    state: State<'_, AppState>,
    request: fm_transport_dto::ReadNoteRequestDto,
) -> Result<fm_transport_dto::NoteDto, ApplicationErrorDto> {
    state
        .service
        .read_note(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Drafts a note from a terminal assistant session for review; nothing is written (task 0337).
#[tauri::command]
pub(crate) async fn draft_note(
    state: State<'_, AppState>,
    request: fm_transport_dto::DraftNoteRequestDto,
) -> Result<fm_transport_dto::NoteDraftDto, fm_transport_dto::ChatFailureDto> {
    state.service.draft_note(request).await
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

/// Generates one bounded batch through the image role (task 0325). Nothing is written to disk: the
/// images are held in the backend's short-lived store until they are saved or discarded.
#[tauri::command]
pub(crate) async fn generate_images(
    state: State<'_, AppState>,
    request: fm_transport_dto::GenerateImagesRequestDto,
) -> Result<fm_transport_dto::ImageBatchDto, ApplicationErrorDto> {
    state
        .service
        .generate_images(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists the remembered image prompts, most recently used first.
#[tauri::command]
pub(crate) fn list_image_prompts(
    state: State<'_, AppState>,
) -> Result<Vec<fm_transport_dto::ImagePromptDto>, ApplicationErrorDto> {
    state
        .service
        .list_image_prompts()
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Remembers an image prompt with its settings.
#[tauri::command]
pub(crate) fn save_image_prompt(
    state: State<'_, AppState>,
    prompt: fm_transport_dto::ImagePromptDto,
) -> Result<fm_transport_dto::ImagePromptDto, ApplicationErrorDto> {
    state
        .service
        .save_image_prompt(prompt)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Forgets one remembered image prompt.
#[tauri::command]
pub(crate) fn delete_image_prompt(
    state: State<'_, AppState>,
    prompt_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_image_prompt(prompt_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// The saved window toolbar layout, or `None` while the shipped default applies.
#[tauri::command]
pub(crate) fn get_toolbar_layout(
    state: State<'_, AppState>,
) -> Result<Option<fm_transport_dto::ToolbarLayoutDto>, ApplicationErrorDto> {
    state
        .service
        .get_toolbar_layout()
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Replaces the saved window toolbar layout.
#[tauri::command]
pub(crate) fn save_toolbar_layout(
    state: State<'_, AppState>,
    layout: fm_transport_dto::ToolbarLayoutDto,
) -> Result<fm_transport_dto::ToolbarLayoutDto, ApplicationErrorDto> {
    state
        .service
        .save_toolbar_layout(layout)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Forgets the saved window toolbar layout.
#[tauri::command]
pub(crate) fn reset_toolbar_layout(state: State<'_, AppState>) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .reset_toolbar_layout()
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Writes one stored image to the chosen folder and file name. An existing file is refused until the
/// person asks for it to be replaced.
#[tauri::command]
pub(crate) async fn save_generated_image(
    state: State<'_, AppState>,
    request: fm_transport_dto::SaveGeneratedImageRequestDto,
) -> Result<fm_transport_dto::SaveGeneratedImageResponseDto, ApplicationErrorDto> {
    state
        .service
        .save_generated_image(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// How far one running generation has got, as its endpoint reported it. `None` when the endpoint
/// has said nothing about its work.
#[tauri::command]
pub(crate) fn get_image_generation_progress(
    state: State<'_, AppState>,
    request_id: Uuid,
) -> Option<fm_transport_dto::ImageGenerationProgressDto> {
    state.service.image_generation_progress(request_id)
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

/// Persists plugin enablement through the shared service.
#[tauri::command]
pub(crate) fn enable_plugin(
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .set_plugin_enabled(plugin_id, true)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns one plugin's bounded diagnostic log through the shared service.
#[tauri::command]
pub(crate) fn get_plugin_logs(
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<Vec<PluginLogEntryDto>, ApplicationErrorDto> {
    state
        .service
        .plugin_logs(&plugin_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Renders one file with an enabled plugin's sandboxed preview contribution (task 0142),
/// mirroring the HTTP `POST /api/v1/plugins/{pluginId}/preview` route.
#[tauri::command]
pub(crate) async fn render_plugin_preview(
    state: State<'_, AppState>,
    plugin_id: String,
    request: fm_transport_dto::RenderPluginPreviewRequestDto,
) -> Result<fm_transport_dto::PluginPreviewResultDto, ApplicationErrorDto> {
    state
        .service
        .render_plugin_preview(&plugin_id, request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Serves one SVG asset from an enabled plugin's icon theme (task 0095), mirroring the HTTP
/// `GET /api/v1/plugins/{pluginId}/icon-theme/asset` route.
#[tauri::command]
pub(crate) fn get_plugin_icon_theme_asset(
    state: State<'_, AppState>,
    plugin_id: String,
    path: String,
) -> Result<String, ApplicationErrorDto> {
    state
        .service
        .plugin_icon_theme_asset(&plugin_id, &path)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Starts a cancellable recursive filename search through the same service
/// method as REST (task 0068).
///
/// Must be `async`: `SearchEngine::start` calls `tokio::task::spawn_blocking`
/// internally, which panics without a live Tokio reactor outside an
/// `async fn` command.
#[tauri::command]
pub(crate) async fn start_search(
    state: State<'_, AppState>,
    request: StartSearchRequestDto,
) -> Result<StartSearchResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_search(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running search through the shared service.
#[tauri::command]
pub(crate) fn cancel_search(
    state: State<'_, AppState>,
    search_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_search(search_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Diffs two files read-only (task 0256), identical to `POST /api/v1/file-diff`.
#[tauri::command]
pub(crate) async fn diff_files(
    state: State<'_, AppState>,
    request: fm_transport_dto::DiffFilesRequestDto,
) -> Result<fm_transport_dto::DiffFilesResponseDto, ApplicationErrorDto> {
    state
        .service
        .diff_files(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns a bounded, optionally differences-only page of a comparison's
/// results, identical in shape to `GET /api/v1/comparisons/{comparisonId}`.
#[tauri::command]
pub(crate) fn get_comparison(
    state: State<'_, AppState>,
    comparison_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
    differences_only: Option<bool>,
) -> Result<ComparisonPageDto, ApplicationErrorDto> {
    state
        .service
        .get_comparison_page(
            comparison_id,
            offset.unwrap_or(0),
            limit.unwrap_or(200),
            differences_only.unwrap_or(false),
        )
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running comparison through the shared service.
#[tauri::command]
pub(crate) fn cancel_comparison(
    state: State<'_, AppState>,
    comparison_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_comparison(comparison_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Proposes a sync plan from a comparison's current results, identical in
/// shape to `POST /api/v1/comparisons/{comparisonId}/sync-plan`.
#[tauri::command]
pub(crate) fn generate_sync_plan(
    state: State<'_, AppState>,
    comparison_id: Uuid,
    request: GenerateSyncPlanRequestDto,
) -> Result<SyncPlanDto, ApplicationErrorDto> {
    state
        .service
        .generate_sync_plan(comparison_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Applies a (possibly user-edited) sync plan through the shared service,
/// identical in shape to
/// `POST /api/v1/comparisons/{comparisonId}/apply-sync-plan`.
#[tauri::command]
pub(crate) fn apply_sync_plan(
    state: State<'_, AppState>,
    comparison_id: Uuid,
    request: ApplySyncPlanRequestDto,
) -> Result<ApplySyncPlanResponseDto, ApplicationErrorDto> {
    state
        .service
        .apply_sync_plan(comparison_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns a bounded page of a checksum job's results, identical in shape to
/// `GET /api/v1/checksums/{jobId}`.
#[tauri::command]
pub(crate) fn get_checksums(
    state: State<'_, AppState>,
    job_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
) -> Result<ChecksumPageDto, ApplicationErrorDto> {
    state
        .service
        .get_checksum_page(job_id, offset.unwrap_or(0), limit.unwrap_or(200))
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running checksum job through the shared service.
#[tauri::command]
pub(crate) fn cancel_checksums(
    state: State<'_, AppState>,
    job_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_checksums(job_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Renders a job's results as checksum-file text, identical in shape to
/// `POST /api/v1/checksums/{jobId}/checksum-file`.
#[tauri::command]
pub(crate) fn render_checksum_file(
    state: State<'_, AppState>,
    job_id: Uuid,
    request: RenderChecksumFileRequestDto,
) -> Result<ChecksumFileDto, ApplicationErrorDto> {
    state
        .service
        .render_checksum_file(job_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Writes a job's results to a checksum file, identical in shape to
/// `POST /api/v1/checksums/{jobId}/save`.
///
/// Saving goes through the shared service and the provider's `WRITE` path
/// rather than a native Tauri save dialog, so the desktop and web hosts
/// create files by exactly the same audited route (spec §35, task 0077).
#[tauri::command]
pub(crate) async fn save_checksum_file(
    state: State<'_, AppState>,
    job_id: Uuid,
    request: SaveChecksumFileRequestDto,
) -> Result<SaveChecksumFileResponseDto, ApplicationErrorDto> {
    state
        .service
        .save_checksum_file(job_id, request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Verifies a job's digests against an existing checksum file, identical in
/// shape to `POST /api/v1/checksums/{jobId}/verify`.
#[tauri::command]
pub(crate) fn verify_checksum_file(
    state: State<'_, AppState>,
    job_id: Uuid,
    request: VerifyChecksumFileRequestDto,
) -> Result<VerificationReportDto, ApplicationErrorDto> {
    state
        .service
        .verify_checksum_file(job_id, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns a bounded page of a duplicate scan's grouped results, identical
/// in shape to `GET /api/v1/duplicate-scans/{scanId}`.
#[tauri::command]
pub(crate) fn get_duplicate_scan(
    state: State<'_, AppState>,
    scan_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
) -> Result<DuplicatePageDto, ApplicationErrorDto> {
    state
        .service
        .get_duplicate_page(scan_id, offset.unwrap_or(0), limit.unwrap_or(200))
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running duplicate scan through the shared service.
#[tauri::command]
pub(crate) fn cancel_duplicate_scan(
    state: State<'_, AppState>,
    scan_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_duplicate_scan(scan_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Resolves audio-tag and EXIF tokens for multi-rename patterns (task 0267).
#[tauri::command]
pub(crate) async fn resolve_metadata_tokens(
    state: State<'_, AppState>,
    request: fm_transport_dto::ResolveMetadataTokensRequestDto,
) -> Result<fm_transport_dto::ResolveMetadataTokensResponseDto, ApplicationErrorDto> {
    state
        .service
        .resolve_metadata_tokens(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads which attribute edits a selection supports and each entry's current state (task 0258).
#[tauri::command]
pub(crate) async fn inspect_attributes(
    state: State<'_, AppState>,
    request: fm_transport_dto::InspectAttributesRequestDto,
) -> Result<fm_transport_dto::InspectAttributesResponseDto, ApplicationErrorDto> {
    state
        .service
        .inspect_attributes(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Detects the split set a selection of part files belongs to (task 0257).
#[tauri::command]
pub(crate) async fn inspect_split_set(
    state: State<'_, AppState>,
    request: fm_transport_dto::InspectSplitSetRequestDto,
) -> Result<fm_transport_dto::InspectSplitSetResponseDto, ApplicationErrorDto> {
    state
        .service
        .inspect_split_set(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Counts the entries an attribute change would touch (task 0258).
#[tauri::command]
pub(crate) async fn preview_attribute_change(
    state: State<'_, AppState>,
    request: fm_transport_dto::PreviewAttributeChangeRequestDto,
) -> Result<fm_transport_dto::PreviewAttributeChangeResponseDto, ApplicationErrorDto> {
    state
        .service
        .preview_attribute_change(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads all EXIF, GPS, IPTC, XMP and ICC tags of an image (task 0273).
#[tauri::command]
pub(crate) async fn read_image_metadata(
    state: State<'_, AppState>,
    request: fm_transport_dto::ReadImageMetadataRequestDto,
) -> Result<fm_transport_dto::ImageMetadataDto, ApplicationErrorDto> {
    state
        .service
        .read_image_metadata(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads GPS positions and capture times of many images (task 0276).
#[tauri::command]
pub(crate) async fn read_image_gps(
    state: State<'_, AppState>,
    request: fm_transport_dto::ReadImageGpsRequestDto,
) -> Result<fm_transport_dto::ReadImageGpsResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_image_gps(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads a short display summary of many images for grid captions and tooltips (task 0347).
#[tauri::command]
pub(crate) async fn read_image_summaries(
    state: State<'_, AppState>,
    request: fm_transport_dto::ReadImageSummariesRequestDto,
) -> Result<fm_transport_dto::ReadImageSummariesResponseDto, ApplicationErrorDto> {
    state
        .service
        .read_image_summaries(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads a GeoJSON, GPX, KML or KMZ file into GeoJSON features (task 0277).
#[tauri::command]
pub(crate) async fn read_geo_file(
    state: State<'_, AppState>,
    request: fm_transport_dto::ReadGeoFileRequestDto,
) -> Result<fm_transport_dto::GeoDocumentDto, ApplicationErrorDto> {
    state
        .service
        .read_geo_file(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reports what converting geographic files would lose (task 0281).
#[tauri::command]
pub(crate) async fn preview_geo_conversion(
    state: State<'_, AppState>,
    request: fm_transport_dto::PreviewGeoConversionRequestDto,
) -> Result<fm_transport_dto::PreviewGeoConversionResponseDto, ApplicationErrorDto> {
    state
        .service
        .preview_geo_conversion(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reports sizes and statistics of a minification (task 0282).
#[tauri::command]
pub(crate) async fn preview_geo_minify(
    state: State<'_, AppState>,
    request: fm_transport_dto::PreviewGeoMinifyRequestDto,
) -> Result<fm_transport_dto::PreviewGeoMinifyResponseDto, ApplicationErrorDto> {
    state
        .service
        .preview_geo_minify(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Converts GeoJSON text into another text format (task 0281).
#[tauri::command]
pub(crate) async fn convert_geo_text(
    state: State<'_, AppState>,
    request: fm_transport_dto::ConvertGeoTextRequestDto,
) -> Result<fm_transport_dto::ConvertGeoTextResponseDto, ApplicationErrorDto> {
    state
        .service
        .convert_geo_text(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Parses GeoJSON text for live validation in editors (task 0278).
#[tauri::command]
pub(crate) async fn parse_geo_text(
    state: State<'_, AppState>,
    request: fm_transport_dto::ParseGeoTextRequestDto,
) -> Result<fm_transport_dto::GeoDocumentDto, ApplicationErrorDto> {
    state
        .service
        .parse_geo_text(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns a bounded page of a music duplicate scan, identical in shape to
/// `GET /api/v1/music-duplicate-scans/{scanId}`.
#[tauri::command]
pub(crate) fn get_music_duplicate_scan(
    state: State<'_, AppState>,
    scan_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
) -> Result<fm_transport_dto::MusicDuplicatePageDto, ApplicationErrorDto> {
    state
        .service
        .get_music_duplicate_page(scan_id, offset.unwrap_or(0), limit.unwrap_or(200))
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running music duplicate scan through the shared service.
#[tauri::command]
pub(crate) fn cancel_music_duplicate_scan(
    state: State<'_, AppState>,
    scan_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_music_duplicate_scan(scan_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Runs a watched-folder settings command or starts a preview job.
#[tauri::command]
pub(crate) async fn manage_watched_folders(
    state: State<'_, AppState>,
    request: fm_transport_dto::watched_folders::OrganizerRequest,
) -> Result<fm_transport_dto::watched_folders::OrganizerResponse, ApplicationErrorDto> {
    state
        .service
        .watched_folder(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns a bounded page of a snapshot job, identical in shape to
/// `GET /api/v1/snapshot-jobs/{jobId}`.
#[tauri::command]
pub(crate) fn get_snapshot_job(
    state: State<'_, AppState>,
    job_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
) -> Result<fm_transport_dto::SnapshotJobPageDto, ApplicationErrorDto> {
    state
        .service
        .get_snapshot_job_page(job_id, offset.unwrap_or(0), limit.unwrap_or(200))
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running snapshot job through the shared service.
#[tauri::command]
pub(crate) fn cancel_snapshot_job(
    state: State<'_, AppState>,
    job_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_snapshot_job(job_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Returns a bounded page of a broken-link scan, identical in shape to
/// `GET /api/v1/link-doctor-scans/{scanId}`.
#[tauri::command]
pub(crate) fn get_link_doctor_scan(
    state: State<'_, AppState>,
    scan_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
) -> Result<fm_transport_dto::LinkDoctorPageDto, ApplicationErrorDto> {
    state
        .service
        .get_link_doctor_page(scan_id, offset.unwrap_or(0), limit.unwrap_or(200))
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running broken-link scan through the shared service.
#[tauri::command]
pub(crate) fn cancel_link_doctor_scan(
    state: State<'_, AppState>,
    scan_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_link_doctor_scan(scan_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Starts a photo annotation job over a consented folder through the shared service (task 0425).
///
/// Must be `async` so the job task is spawned on the Tokio runtime.
#[tauri::command]
pub(crate) async fn start_photo_job(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoRootRequestDto,
) -> Result<fm_transport_dto::StartPhotoJobResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_photo_job(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Estimates a photo job over a folder before it is confirmed.
#[tauri::command]
pub(crate) async fn estimate_photo_job(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoRootRequestDto,
) -> Result<fm_transport_dto::PhotoEstimateDto, ApplicationErrorDto> {
    state
        .service
        .estimate_photo_job(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns the progress of a photo job, identical in shape to `GET /api/v1/photo-jobs/{jobId}`.
#[tauri::command]
pub(crate) async fn get_photo_job(
    state: State<'_, AppState>,
    job_id: Uuid,
) -> Result<fm_transport_dto::PhotoJobProgressDto, ApplicationErrorDto> {
    state
        .service
        .photo_job_progress(job_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns a page of the failures of a photo job.
#[tauri::command]
pub(crate) async fn get_photo_job_failures(
    state: State<'_, AppState>,
    job_id: Uuid,
    offset: Option<u64>,
    limit: Option<u16>,
) -> Result<fm_transport_dto::PhotoFailuresPageDto, ApplicationErrorDto> {
    state
        .service
        .photo_job_failures(job_id, offset.unwrap_or(0), limit.unwrap_or(100))
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a running photo job.
#[tauri::command]
pub(crate) async fn cancel_photo_job(
    state: State<'_, AppState>,
    job_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .cancel_photo_job(job_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Tags, caption and capture time of many photos, from the index only.
#[tauri::command]
pub(crate) async fn get_photo_briefs(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoBriefsRequestDto,
) -> Result<fm_transport_dto::PhotoBriefsResponseDto, ApplicationErrorDto> {
    state
        .service
        .photo_briefs(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Groups photos by what they show, their tags and when they were taken, with a 2D map.
#[tauri::command]
pub(crate) async fn get_photo_clusters(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoClustersRequestDto,
) -> Result<fm_transport_dto::PhotoClustersResponseDto, ApplicationErrorDto> {
    state
        .service
        .photo_clusters(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns what the photo index holds for one photo.
#[tauri::command]
pub(crate) async fn get_photo_record(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoLocationRequestDto,
) -> Result<fm_transport_dto::PhotoRecordResponseDto, ApplicationErrorDto> {
    state
        .service
        .photo_record(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists photos by where they came from, newest first, with totals.
#[tauri::command]
pub(crate) async fn list_photos_by_source(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoSourceQueryRequestDto,
) -> Result<fm_transport_dto::PhotoSourcePageDto, ApplicationErrorDto> {
    state
        .service
        .photos_by_source(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Every photo a source filter matches (bounded), for selecting them all.
#[tauri::command]
pub(crate) async fn select_photos_by_source(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoSourceSelectionRequestDto,
) -> Result<fm_transport_dto::PhotoSourceSelectionDto, ApplicationErrorDto> {
    state
        .service
        .select_photos_by_source(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Marks photos "this is mine", or takes the mark off.
#[tauri::command]
pub(crate) async fn mark_photos_mine(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoSourceMarkRequestDto,
) -> Result<fm_transport_dto::PhotoSourceMarkResponseDto, ApplicationErrorDto> {
    state
        .service
        .mark_photos_mine(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Takes reused captions off photos so the next job with captions makes real ones.
#[tauri::command]
pub(crate) async fn reset_reused_photo_captions(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoCaptionResetRequestDto,
) -> Result<fm_transport_dto::PhotoCaptionResetResponseDto, ApplicationErrorDto> {
    state
        .service
        .reset_reused_photo_captions(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists sidecars below a folder whose photo is gone.
#[tauri::command]
pub(crate) async fn get_photo_orphans(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoOrphansRequestDto,
) -> Result<fm_transport_dto::PhotoOrphansPageDto, ApplicationErrorDto> {
    state
        .service
        .photo_orphans(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Previews what writing the photo index back to the person's files would add where.
#[tauri::command]
pub(crate) async fn preview_photo_write_back(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoWriteBackRequestDto,
) -> Result<fm_transport_dto::PhotoWriteBackPreviewDto, ApplicationErrorDto> {
    state
        .service
        .preview_photo_write_back(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Starts the write-back of selected photos as an operation (async: it submits to the scheduler).
#[tauri::command]
pub(crate) async fn start_photo_write_back(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoWriteBackRequestDto,
    idempotency_key: Option<String>,
) -> Result<fm_transport_dto::StartPhotoWriteBackResponseDto, ApplicationErrorDto> {
    state
        .service
        .start_photo_write_back(request, idempotency_key)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// The sidecars that would travel with an operation's sources.
#[tauri::command]
pub(crate) async fn get_operation_companions(
    state: State<'_, AppState>,
    request: fm_transport_dto::OperationCompanionsRequestDto,
) -> Result<fm_transport_dto::OperationCompanionsResponseDto, ApplicationErrorDto> {
    state
        .service
        .operation_companions(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Forgets the photo data of a folder.
#[tauri::command]
pub(crate) async fn exclude_photo_folder(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoLocationRequestDto,
) -> Result<fm_transport_dto::PhotoExclusionResponseDto, ApplicationErrorDto> {
    state
        .service
        .exclude_photo_folder(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Finds photos by what they show, with a text query.
#[tauri::command]
pub(crate) async fn search_photos(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoSearchRequestDto,
) -> Result<fm_transport_dto::PhotoSearchResponseDto, ApplicationErrorDto> {
    state
        .service
        .search_photos(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Searches for files that could replace a missing link target.
#[tauri::command]
pub(crate) async fn find_link_replacements(
    state: State<'_, AppState>,
    request: fm_transport_dto::FindLinkReplacementsRequestDto,
) -> Result<fm_transport_dto::FindLinkReplacementsResponseDto, ApplicationErrorDto> {
    state
        .service
        .find_link_replacements(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns safe generation-provider defaults, equivalent to the HTTP API.
#[tauri::command]
pub(crate) fn list_llm_profile_presets(state: State<'_, AppState>) -> Vec<LlmProfilePresetDto> {
    state.service.list_llm_profile_presets()
}

/// Reads the installation's first-run AI setup state.
#[tauri::command]
pub(crate) fn llm_discovery_status(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::LlmDiscoveryStatusDto, ApplicationErrorDto> {
    state
        .service
        .llm_discovery_status()
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists local servers that responded to a predefined model-list request.
#[tauri::command]
pub(crate) async fn detect_local_llm_servers(
    state: State<'_, AppState>,
) -> Result<Vec<fm_transport_dto::DetectedLlmServerDto>, ApplicationErrorDto> {
    state
        .service
        .detect_local_llm_servers()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Saves an explicit first-run AI setup decision.
#[tauri::command]
pub(crate) fn choose_llm_discovery(
    state: State<'_, AppState>,
    choice: fm_transport_dto::LlmDiscoveryChoiceDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .choose_llm_discovery(choice)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists saved generation profiles without credential identifiers.
#[tauri::command]
pub(crate) fn list_llm_profiles(
    state: State<'_, AppState>,
) -> Result<Vec<LlmProfileDto>, ApplicationErrorDto> {
    state
        .service
        .list_llm_profiles()
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Creates a named generation profile.
#[tauri::command]
pub(crate) async fn create_llm_profile(
    state: State<'_, AppState>,
    request: SaveLlmProfileRequestDto,
) -> Result<LlmProfileDto, ApplicationErrorDto> {
    state
        .service
        .create_llm_profile(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Updates a named generation profile.
#[tauri::command]
pub(crate) async fn update_llm_profile(
    state: State<'_, AppState>,
    profile_id: Uuid,
    request: SaveLlmProfileRequestDto,
) -> Result<LlmProfileDto, ApplicationErrorDto> {
    state
        .service
        .update_llm_profile(profile_id, request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes a profile with explicit credential handling.
#[tauri::command]
pub(crate) async fn delete_llm_profile(
    state: State<'_, AppState>,
    profile_id: Uuid,
    request: DeleteLlmProfileRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_llm_profile(profile_id, request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Persists a credential-free profile clone.
#[tauri::command]
pub(crate) fn clone_llm_profile(
    state: State<'_, AppState>,
    profile_id: Uuid,
) -> Result<LlmProfileDto, ApplicationErrorDto> {
    state
        .service
        .clone_llm_profile(profile_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Returns non-secret export configuration.
#[tauri::command]
pub(crate) fn export_llm_profile(
    state: State<'_, AppState>,
    profile_id: Uuid,
) -> Result<LlmProfileExportDto, ApplicationErrorDto> {
    state
        .service
        .export_llm_profile(profile_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Classifies an endpoint URL as local or cloud, with the rule that governs consent.
#[tauri::command]
pub(crate) fn classify_llm_endpoint(
    state: State<'_, AppState>,
    base_url: String,
) -> Result<LlmEndpointLocalityDto, ApplicationErrorDto> {
    state
        .service
        .classify_llm_endpoint(&base_url)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists the role bindings (chat, embeddings).
#[tauri::command]
pub(crate) fn list_llm_roles(
    state: State<'_, AppState>,
) -> Result<LlmRolesDto, ApplicationErrorDto> {
    state
        .service
        .list_llm_roles()
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Binds a role to an endpoint and model.
#[tauri::command]
pub(crate) fn set_llm_role(
    state: State<'_, AppState>,
    role: LlmRoleDto,
    request: SaveLlmRoleRequestDto,
) -> Result<LlmRolesDto, ApplicationErrorDto> {
    state
        .service
        .set_llm_role(role, request)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Clears a role binding.
#[tauri::command]
pub(crate) fn clear_llm_role(
    state: State<'_, AppState>,
    role: LlmRoleDto,
) -> Result<LlmRolesDto, ApplicationErrorDto> {
    state
        .service
        .clear_llm_role(role)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Records consent for a profile's cloud host from the endpoint editor.
#[tauri::command]
pub(crate) fn grant_llm_profile_consent(
    state: State<'_, AppState>,
    profile_id: Uuid,
) -> Result<LlmProfileDto, ApplicationErrorDto> {
    state
        .service
        .grant_llm_profile_consent(profile_id)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Activates a profile and records informed cloud consent when supplied.
#[tauri::command]
pub(crate) fn activate_llm_profile(
    state: State<'_, AppState>,
    profile_id: Uuid,
    consent: bool,
) -> Result<LlmProfileDto, ApplicationErrorDto> {
    state
        .service
        .activate_llm_profile(profile_id, consent)
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Runs the bounded synthetic compatibility probe.
#[tauri::command]
pub(crate) async fn test_llm_profile(
    state: State<'_, AppState>,
    profile_id: Uuid,
) -> Result<LlmProfileTestResultDto, ApplicationErrorDto> {
    state
        .service
        .test_llm_profile(profile_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Discovers provider model identifiers without sending a generation prompt.
#[tauri::command]
pub(crate) async fn discover_llm_profile_models(
    state: State<'_, AppState>,
    profile_id: Uuid,
) -> Result<Vec<String>, ApplicationErrorDto> {
    state
        .service
        .discover_llm_profile_models(profile_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Discovers provider models for an unsaved profile draft.
#[tauri::command]
pub(crate) async fn discover_llm_profile_draft_models(
    state: State<'_, AppState>,
    request: SaveLlmProfileRequestDto,
) -> Result<Vec<String>, ApplicationErrorDto> {
    state
        .service
        .discover_llm_profile_draft_models(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Discovers bounded advertised limits for the selected model in a draft.
#[tauri::command]
pub(crate) async fn discover_llm_profile_draft_model_limits(
    state: State<'_, AppState>,
    request: SaveLlmProfileRequestDto,
) -> Result<LlmModelLimitsDto, ApplicationErrorDto> {
    state
        .service
        .discover_llm_profile_draft_model_limits(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Prepares representative key passages without contacting a generation endpoint.
#[tauri::command]
pub(crate) async fn preview_document_summary(
    state: State<'_, AppState>,
    request: PreviewDocumentSummaryRequestDto,
) -> Result<DocumentSummaryPreviewDto, ApplicationErrorDto> {
    state
        .service
        .preview_document_summary(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Generates and publishes a confirmed representative summary.
#[tauri::command]
pub(crate) async fn generate_document_summary(
    state: State<'_, AppState>,
    request: GenerateDocumentSummaryRequestDto,
) -> Result<DocumentSummaryDto, ApplicationErrorDto> {
    state
        .service
        .generate_document_summary(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reads the current generated summary for one authorized occurrence.
#[tauri::command]
pub(crate) async fn get_document_summary(
    state: State<'_, AppState>,
    request: GetDocumentSummaryRequestDto,
) -> Result<Option<DocumentSummaryDto>, ApplicationErrorDto> {
    state
        .service
        .get_document_summary(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reports whether themes are available for a scope and its current index revision.
#[tauri::command]
pub(crate) async fn get_corpus_theme_status(
    state: State<'_, AppState>,
    request: fm_transport_dto::GetCorpusThemeStatusRequestDto,
) -> Result<fm_transport_dto::CorpusThemeStatusDto, ApplicationErrorDto> {
    state
        .service
        .get_corpus_theme_status(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Lists the authorized sources contributing to one theme.
#[tauri::command]
pub(crate) async fn get_corpus_theme_sources(
    state: State<'_, AppState>,
    request: fm_transport_dto::GetCorpusThemeSourcesRequestDto,
) -> Result<fm_transport_dto::CorpusThemeSourcesDto, ApplicationErrorDto> {
    state
        .service
        .get_corpus_theme_sources(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Discovers labelled themes across the authorized chunks of a scope.
#[tauri::command]
pub(crate) async fn analyze_corpus_themes(
    state: State<'_, AppState>,
    request: fm_transport_dto::AnalyzeCorpusThemesRequestDto,
) -> Result<fm_transport_dto::CorpusThemesResponseDto, ApplicationErrorDto> {
    state
        .service
        .analyze_corpus_themes(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Groups the authorized documents of a scope by the concepts of a SKOS vocabulary.
#[tauri::command]
pub(crate) async fn analyze_vocabulary_themes(
    state: State<'_, AppState>,
    request: fm_transport_dto::AnalyzeVocabularyThemesRequestDto,
) -> Result<fm_transport_dto::VocabularyThemesResponseDto, ApplicationErrorDto> {
    state
        .service
        .analyze_vocabulary_themes(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Exports the themes of a scope to a file.
#[tauri::command]
pub(crate) async fn export_corpus_themes(
    state: State<'_, AppState>,
    request: fm_transport_dto::ExportCorpusThemesRequestDto,
) -> Result<fm_transport_dto::ExportCorpusThemesResponseDto, ApplicationErrorDto> {
    state
        .service
        .export_corpus_themes(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Previews authorized local evidence before grounded generation.
#[tauri::command]
pub(crate) async fn preview_rag(
    state: State<'_, AppState>,
    request: fm_transport_dto::PreviewRagRequestDto,
    operation_id: Uuid,
) -> Result<fm_transport_dto::RagPreviewDto, ApplicationErrorDto> {
    state
        .service
        .preview_rag_operation(&desktop_semantic_access(), request, operation_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Generates one read-only grounded answer.
#[tauri::command]
pub(crate) async fn generate_rag_answer(
    state: State<'_, AppState>,
    request: fm_transport_dto::GenerateRagAnswerRequestDto,
    operation_id: Uuid,
) -> Result<fm_transport_dto::GenerateRagAnswerResponseDto, ApplicationErrorDto> {
    state
        .service
        .generate_rag_answer_operation(&desktop_semantic_access(), request, operation_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Resolves one opaque citation against current local authorization.
#[tauri::command]
pub(crate) async fn resolve_rag_citation(
    state: State<'_, AppState>,
    request: fm_transport_dto::ResolveRagCitationRequestDto,
) -> Result<fm_transport_dto::ResolvedRagCitationDto, ApplicationErrorDto> {
    state
        .service
        .resolve_rag_citation(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Reports independent knowledge retrieval and answer capabilities.
#[tauri::command]
pub(crate) async fn get_knowledge_capabilities(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::KnowledgeCapabilitiesDto, ApplicationErrorDto> {
    Ok(state.service.knowledge_capabilities().await)
}

/// Lists indexed roots a knowledge search may be scoped to.
#[tauri::command]
pub(crate) async fn list_knowledge_roots(
    state: State<'_, AppState>,
    request: fm_transport_dto::ListKnowledgeRootsRequestDto,
) -> Result<Vec<fm_transport_dto::KnowledgeRootDto>, ApplicationErrorDto> {
    state
        .service
        .list_knowledge_roots(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Interprets DSL or natural-language composer text without an LLM.
#[tauri::command]
pub(crate) async fn parse_knowledge_query(
    state: State<'_, AppState>,
    request: fm_transport_dto::ParseKnowledgeQueryRequestDto,
) -> Result<fm_transport_dto::KnowledgeQueryInterpretationDto, ApplicationErrorDto> {
    Ok(state.service.parse_knowledge_query(request))
}

/// Builds the deterministic retrieval plan without executing it.
#[tauri::command]
pub(crate) async fn plan_knowledge_search(
    state: State<'_, AppState>,
    request: fm_transport_dto::PlanKnowledgeSearchRequestDto,
) -> Result<fm_transport_dto::KnowledgeSearchPlanDto, ApplicationErrorDto> {
    state
        .service
        .plan_knowledge_search(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Executes one search-only knowledge retrieval.
#[tauri::command]
pub(crate) async fn execute_knowledge_search(
    state: State<'_, AppState>,
    request: fm_transport_dto::ExecuteKnowledgeSearchRequestDto,
) -> Result<fm_transport_dto::KnowledgeSearchResultDto, ApplicationErrorDto> {
    state
        .service
        .execute_knowledge_search(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Resolves one opaque evidence source into an exact navigable location.
#[tauri::command]
pub(crate) async fn resolve_knowledge_source(
    state: State<'_, AppState>,
    request: fm_transport_dto::ResolveKnowledgeSourceRequestDto,
) -> Result<fm_transport_dto::KnowledgeSourceLocationDto, ApplicationErrorDto> {
    state
        .service
        .resolve_knowledge_source(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Generates one optional answer from an already-inspected evidence set.
///
/// Behaviorally identical to `POST /api/v1/semantic/knowledge/answer`: the
/// answer comes from the cached evidence set named by its fingerprint, and
/// retrieval is never rerun here.
#[tauri::command]
pub(crate) async fn generate_knowledge_answer(
    state: State<'_, AppState>,
    request: fm_transport_dto::GenerateKnowledgeAnswerRequestDto,
) -> Result<fm_transport_dto::KnowledgeAnswerDto, ApplicationErrorDto> {
    state
        .service
        .generate_knowledge_answer(&desktop_semantic_access(), request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

/// Lists every stored connection profile with its current runtime status,
/// identical in shape to `GET /api/v1/connections` (task 0103).
#[tauri::command]
pub(crate) async fn list_connections(
    state: State<'_, AppState>,
) -> Result<Vec<ConnectionDto>, ApplicationErrorDto> {
    state
        .service
        .list_connections()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Creates and persists a new connection profile, identical in shape to
/// `POST /api/v1/connections`.
#[tauri::command]
pub(crate) async fn create_connection(
    state: State<'_, AppState>,
    request: CreateConnectionRequestDto,
) -> Result<ConnectionDto, ApplicationErrorDto> {
    state
        .service
        .create_connection(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Loads a single connection profile by id, identical in shape to
/// `GET /api/v1/connections/{connectionId}`.
#[tauri::command]
pub(crate) async fn get_connection(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<ConnectionDto, ApplicationErrorDto> {
    state
        .service
        .get_connection(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Updates an existing connection profile, identical in shape to
/// `PUT /api/v1/connections/{connectionId}`.
#[tauri::command]
pub(crate) async fn update_connection(
    state: State<'_, AppState>,
    connection_id: Uuid,
    request: UpdateConnectionRequestDto,
) -> Result<ConnectionDto, ApplicationErrorDto> {
    state
        .service
        .update_connection(connection_id, request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Deletes a connection profile and its stored credential, if any, identical
/// in shape to `DELETE /api/v1/connections/{connectionId}`.
#[tauri::command]
pub(crate) async fn delete_connection(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .delete_connection(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Attempts to connect, identical in shape to
/// `POST /api/v1/connections/{connectionId}/connect`. See
/// `fm_connections::ConnectionService`'s documentation for the honest scope
/// of this operation before task 0104/0106 register a real protocol dialer.
#[tauri::command]
pub(crate) async fn connect_connection(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<ConnectionDto, ApplicationErrorDto> {
    state
        .service
        .connect_connection(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Marks a connection as disconnected, identical in shape to
/// `POST /api/v1/connections/{connectionId}/disconnect`.
#[tauri::command]
pub(crate) async fn disconnect_connection(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<ConnectionDto, ApplicationErrorDto> {
    state
        .service
        .disconnect_connection(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Checks whether a connection's configuration and credential are currently
/// usable, without changing its tracked status, identical in shape to
/// `POST /api/v1/connections/{connectionId}/test`.
#[tauri::command]
pub(crate) async fn test_connection(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<ConnectionDto, ApplicationErrorDto> {
    state
        .service
        .test_connection(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Probes an SSH connection's currently presented host key without
/// authenticating, identical in shape to
/// `POST /api/v1/connections/{connectionId}/hostKey/probe` (task 0104, spec
/// §6.4).
#[tauri::command]
pub(crate) async fn probe_ssh_host_key(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<HostKeyProbeDto, ApplicationErrorDto> {
    state
        .service
        .probe_ssh_host_key(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Accepts (persists) a host-key fingerprint for an SSH connection,
/// identical in shape to
/// `POST /api/v1/connections/{connectionId}/hostKey/accept` (task 0104,
/// spec §6.4).
#[tauri::command]
pub(crate) async fn accept_ssh_host_key(
    state: State<'_, AppState>,
    connection_id: Uuid,
    request: AcceptSshHostKeyRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .accept_ssh_host_key(connection_id, request.fingerprint)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Begins a OneDrive OAuth authorization attempt for a saved connection,
/// identical in shape to
/// `POST /api/v1/connections/{connectionId}/onedrive/authorize` (task
/// 0110). Returns the Microsoft authorization URL for the frontend/host to
/// open in the system browser; this command never opens one itself.
#[tauri::command]
pub(crate) async fn begin_onedrive_authorization(
    state: State<'_, AppState>,
    connection_id: Uuid,
) -> Result<BeginOneDriveAuthorizationResponseDto, ApplicationErrorDto> {
    state
        .service
        .begin_onedrive_authorization(connection_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Polls a OneDrive authorization attempt's current status, identical in
/// shape to `GET /api/v1/onedrive/authorizations/{attemptId}` (task 0110).
#[tauri::command]
pub(crate) async fn get_onedrive_authorization_attempt(
    state: State<'_, AppState>,
    attempt_id: Uuid,
) -> Result<OneDriveAuthorizationAttemptDto, ApplicationErrorDto> {
    state
        .service
        .onedrive_authorization_attempt(attempt_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

/// Cancels a pending OneDrive authorization attempt, identical in shape to
/// `POST /api/v1/onedrive/authorizations/{attemptId}/cancel` (task 0110).
#[tauri::command]
pub(crate) async fn cancel_onedrive_authorization(
    state: State<'_, AppState>,
    attempt_id: Uuid,
) -> Result<OneDriveAuthorizationAttemptDto, ApplicationErrorDto> {
    state
        .service
        .cancel_onedrive_authorization(attempt_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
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

#[tauri::command]
pub(crate) async fn get_faces_component(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::FacesComponentStatusDto, ApplicationErrorDto> {
    state
        .service
        .faces_status()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn remove_faces_component(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::RemoveFacesResponseDto, ApplicationErrorDto> {
    state
        .service
        .remove_faces()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn enable_faces(
    state: State<'_, AppState>,
    request: fm_transport_dto::EnableFacesRequestDto,
) -> Result<fm_transport_dto::FacesComponentStatusDto, ApplicationErrorDto> {
    state
        .service
        .enable_faces(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn install_faces(
    state: State<'_, AppState>,
) -> Result<fm_transport_dto::FacesComponentStatusDto, ApplicationErrorDto> {
    state
        .service
        .install_faces()
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn list_face_clusters(
    state: State<'_, AppState>,
    request: fm_transport_dto::ListFaceClustersRequestDto,
) -> Result<fm_transport_dto::FaceClusterPageDto, ApplicationErrorDto> {
    state
        .service
        .face_clusters(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn name_face_cluster(
    state: State<'_, AppState>,
    request: fm_transport_dto::NameFaceClusterRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .name_face_cluster(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn merge_face_clusters(
    state: State<'_, AppState>,
    request: fm_transport_dto::MergeFaceClustersRequestDto,
) -> Result<(), ApplicationErrorDto> {
    state
        .service
        .merge_face_clusters(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn split_face_cluster(
    state: State<'_, AppState>,
    request: fm_transport_dto::SplitFaceClusterRequestDto,
) -> Result<fm_transport_dto::SplitFaceClusterResponseDto, ApplicationErrorDto> {
    state
        .service
        .split_face_cluster(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn reject_faces(
    state: State<'_, AppState>,
    request: fm_transport_dto::RejectFacesRequestDto,
) -> Result<fm_transport_dto::RejectFacesResponseDto, ApplicationErrorDto> {
    state
        .service
        .reject_faces(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn search_photos_of_person(
    state: State<'_, AppState>,
    request: fm_transport_dto::PhotoSearchRequestDto,
) -> Result<fm_transport_dto::PhotoSearchResponseDto, ApplicationErrorDto> {
    state
        .service
        .search_photos_of_person(request)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn get_face_detail(
    state: State<'_, AppState>,
    face_id: String,
) -> Result<fm_transport_dto::FaceDetailDto, ApplicationErrorDto> {
    state
        .service
        .face_detail(&face_id)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}

#[tauri::command]
pub(crate) async fn get_face_crop(
    state: State<'_, AppState>,
    face_id: String,
    edge: Option<u32>,
) -> Result<Vec<u8>, ApplicationErrorDto> {
    state
        .service
        .face_crop(&face_id, edge)
        .await
        .map_err(|error| error.into_dto(Uuid::new_v4()))
}
