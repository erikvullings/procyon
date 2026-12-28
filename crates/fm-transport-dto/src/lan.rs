//! Sending files between computers on the local network (task 0453).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::LocationDto;

/// A device that was paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanPeerDto {
    /// Its id.
    pub id: Uuid,
    /// The name it is shown with.
    pub name: String,
    /// Whether it is announcing itself now.
    pub online: bool,
    /// Where its offers go without asking, if chosen.
    pub auto_accept_folder: Option<LocationDto>,
}

/// A device seen on the network that is not paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanDeviceDto {
    /// Its id.
    pub id: Uuid,
    /// The name it gives itself.
    pub name: String,
}

/// Files a paired device wants to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanOfferDto {
    /// Which offer to answer.
    pub id: Uuid,
    /// The sender.
    pub name: String,
    /// The names of the offered files and folders.
    pub items: Vec<String>,
    /// How many files there are.
    pub files: u64,
    /// Their total size.
    pub bytes: u64,
}

/// Where transfer between computers stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanStatusDto {
    /// Whether this computer listens and announces itself.
    pub enabled: bool,
    /// The name others see.
    pub device_name: String,
    /// Paired devices.
    pub peers: Vec<LanPeerDto>,
    /// Unpaired devices seen now.
    pub devices: Vec<LanDeviceDto>,
    /// Offers waiting for an answer.
    pub offers: Vec<LanOfferDto>,
}

/// What happens when a received name is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LanConflictPolicyDto {
    /// The new file gets a number.
    KeepBoth,
    /// The new file replaces the old one.
    Replace,
    /// The old file stays.
    Skip,
}

/// Switch listening on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureLanRequestDto {
    /// Whether to listen.
    pub enabled: bool,
    /// The name others see.
    pub device_name: String,
}

/// Pair with a device showing a code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PairLanDeviceRequestDto {
    /// The device.
    pub device: Uuid,
    /// The code it shows.
    pub code: String,
}

/// Change a paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLanPeerRequestDto {
    /// The device.
    pub device: Uuid,
    /// The name to show.
    pub name: String,
    /// Where to take its offers without asking.
    pub auto_accept_folder: Option<LocationDto>,
}

/// One paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanDeviceRequestDto {
    /// The device.
    pub device: Uuid,
}

/// Send to a paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SendToLanDeviceRequestDto {
    /// The device.
    pub device: Uuid,
    /// The files and folders.
    pub sources: Vec<LocationDto>,
}

/// Accept an offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AcceptLanOfferRequestDto {
    /// The offer.
    pub offer: Uuid,
    /// Where to put it.
    pub folder: LocationDto,
    /// What happens to taken names.
    pub policy: LanConflictPolicyDto,
}

/// One offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanOfferRequestDto {
    /// The offer.
    pub offer: Uuid,
}
