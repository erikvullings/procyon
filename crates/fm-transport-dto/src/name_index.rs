//! Procyon's own file name index (task 0564).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// How far one folder's index is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NameIndexStateDto {
    /// Being read; searches do not use it yet.
    Building,
    /// Current and used by searches.
    Ready,
    /// Not used; `problem` says why.
    Failed,
}

/// One indexed folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NameIndexFolderDto {
    /// The folder.
    pub location: LocationDto,
    /// How far its index is.
    pub state: NameIndexStateDto,
    /// Why it is not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Names held.
    pub entries: u64,
    /// Size of the saved index.
    pub bytes: u64,
}

/// The index as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NameIndexDto {
    /// The chosen folders; none means the index is off.
    pub folders: Vec<NameIndexFolderDto>,
    /// Folder names the person left out.
    pub excluded: Vec<String>,
    /// Folder names always left out.
    pub always_excluded: Vec<String>,
}

/// What to index. No folders turns the index off and deletes it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureNameIndexDto {
    /// Local folders to index.
    pub folders: Vec<LocationDto>,
    /// Folder names to leave out besides the built-in ones.
    #[serde(default)]
    pub excluded: Vec<String>,
}
