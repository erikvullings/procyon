//! The desktop commands of quick sharing. There is no HTTP counterpart: the page is served by
//! the computer the person sits at.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    LocationDto, OperationConflictPolicyDto, OperationDto, OperationKindDto, OperationStateDto,
    StartOperationRequestDto,
};
use serde::Deserialize;
use tauri::{Runtime, Window};
use uuid::Uuid;

use super::receive::Receiver;
use super::{LanShares, ShareInfo};
use crate::AppState;
use crate::command_failure::CommandFailure;

/// Where files sent back through the page go.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReceiveChoice {
    folder: LocationDto,
    policy: ReceivePolicy,
}

/// What happens when a name is taken. Nobody on the network may replace a file.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ReceivePolicy {
    KeepBoth,
    Skip,
}

fn local_path(location: LocationDto) -> Result<PathBuf, CommandFailure> {
    if location.provider_id != "local" {
        return Err(CommandFailure::platform(
            "only files on this computer can be shared",
        ));
    }
    Location::from(location)
        .to_native_path()
        .map_err(CommandFailure::platform)
}

/// The receiver that moves what arrived into the chosen folder through the operation engine, so
/// that conflicts, progress and history are the same as for any other move.
fn receiver(
    service: Arc<FileManagerService>,
    choice: ReceiveChoice,
) -> Result<Receiver, CommandFailure> {
    let folder = local_path(choice.folder.clone())?;
    let conflict_policy = match choice.policy {
        ReceivePolicy::KeepBoth => OperationConflictPolicyDto::RenameNew,
        ReceivePolicy::Skip => OperationConflictPolicyDto::Skip,
    };
    let destination = choice.folder;
    Receiver::new(&folder, move |staged| {
        let started = Location::from_native_path(staged)
            .map_err(|error| error.to_string())
            .and_then(|source| {
                let request = StartOperationRequestDto {
                    operation_type: OperationKindDto::Move,
                    sources: vec![source.into()],
                    destination: Some(destination.clone()),
                    destinations: vec![],
                    conflict_policy,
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
                    symlink_policy: Default::default(),
                    permanent_delete_confirmed: false,
                    override_read_only: false,
                    link: None,
                    verify_transfer: false,
                    keep_modified_times: None,
                    keep_windows_metadata: None,
                    allow_partial: false,
                };
                service
                    .start_operation(request, None)
                    .map_err(|error| error.to_string())
            });
        let service = Arc::clone(&service);
        Box::pin(async move { finished(&service, started?).await })
    })
    .map_err(CommandFailure::platform)
}

/// Waits for the move to end. Neither policy asks anything, so it does.
async fn finished(service: &FileManagerService, started: OperationDto) -> Result<(), String> {
    loop {
        let operation = service
            .get_operation(started.id.into())
            .map_err(|error| error.to_string())?;
        match operation.state {
            OperationStateDto::Completed | OperationStateDto::CompletedWithWarnings => {
                return Ok(());
            }
            OperationStateDto::Failed
            | OperationStateDto::Cancelled
            | OperationStateDto::Interrupted => {
                return Err("the file could not be moved into the folder".to_owned());
            }
            _ => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

/// Shares files and folders of this computer on the local network, and takes files back into
/// `receive`'s folder when given.
#[tauri::command]
pub(crate) async fn start_lan_share(
    shares: tauri::State<'_, LanShares>,
    state: tauri::State<'_, AppState>,
    sources: Vec<LocationDto>,
    minutes: u32,
    receive: Option<ReceiveChoice>,
) -> Result<ShareInfo, CommandFailure> {
    let paths = sources
        .into_iter()
        .map(local_path)
        .collect::<Result<Vec<_>, _>>()?;
    let receive = receive
        .map(|choice| receiver(Arc::clone(&state.service), choice))
        .transpose()?;
    shares
        .start(paths, Duration::from_secs(u64::from(minutes) * 60), receive)
        .await
        .map_err(CommandFailure::platform)
}

/// Opens the system's share sheet (AirDrop, Mail, Nearby Share) for files of this computer.
#[tauri::command]
pub(crate) async fn share_with_system<R: Runtime>(
    window: Window<R>,
    sources: Vec<LocationDto>,
) -> Result<(), CommandFailure> {
    let paths = sources
        .into_iter()
        .map(local_path)
        .collect::<Result<Vec<_>, _>>()?;
    if paths.is_empty() {
        return Err(CommandFailure::platform("choose something to share"));
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let target = window.clone();
        window
            .run_on_main_thread(move || {
                let _ = sender.send(show(&target, paths));
            })
            .map_err(CommandFailure::platform)?;
        receiver
            .await
            .map_err(CommandFailure::platform)?
            .map_err(CommandFailure::platform)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = window;
        Err(CommandFailure::platform("this system has no share sheet"))
    }
}

#[cfg(target_os = "macos")]
fn show<R: Runtime>(window: &Window<R>, paths: Vec<PathBuf>) -> Result<(), String> {
    let handle = window.ns_window().map_err(|error| error.to_string())?;
    let handle = std::ptr::NonNull::new(handle).ok_or("the window is gone")?;
    fm_platform_macos::show_share_sheet(handle, &paths)
}

#[cfg(target_os = "windows")]
fn show<R: Runtime>(window: &Window<R>, paths: Vec<PathBuf>) -> Result<(), String> {
    let handle = window.hwnd().map_err(|error| error.to_string())?;
    fm_platform_windows::show_share_sheet(handle.0 as isize, paths)
}

/// The shares that are open.
#[tauri::command]
pub(crate) fn list_lan_shares(shares: tauri::State<'_, LanShares>) -> Vec<ShareInfo> {
    shares.list()
}

/// Stops sharing.
#[tauri::command]
pub(crate) fn stop_lan_share(shares: tauri::State<'_, LanShares>, id: Uuid) {
    shares.stop(id);
}
