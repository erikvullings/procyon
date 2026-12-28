//! The desktop commands of quick sharing. There is no HTTP counterpart: the page is served by
//! the computer the person sits at.

use std::time::Duration;

use fm_domain::Location;
use fm_transport_dto::LocationDto;
use uuid::Uuid;

use super::{LanShares, ShareInfo};
use crate::command_failure::CommandFailure;

/// Shares files and folders of this computer on the local network.
#[tauri::command]
pub(crate) async fn start_lan_share(
    shares: tauri::State<'_, LanShares>,
    sources: Vec<LocationDto>,
    minutes: u32,
) -> Result<ShareInfo, CommandFailure> {
    let paths = sources
        .into_iter()
        .map(|source| {
            if source.provider_id != "local" {
                return Err(CommandFailure::platform(
                    "only files on this computer can be shared",
                ));
            }
            Location::from(source)
                .to_native_path()
                .map_err(CommandFailure::platform)
        })
        .collect::<Result<Vec<_>, _>>()?;
    shares
        .start(paths, Duration::from_secs(u64::from(minutes) * 60))
        .await
        .map_err(CommandFailure::platform)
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
