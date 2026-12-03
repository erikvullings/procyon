//! Wire types for Procyon's own tags (task 0330): named, coloured labels the person creates.
//! Separate from macOS Finder tags (`finder_tags`), which are read-only and live in extended
//! attributes.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::location::LocationDto;

/// The fixed palette a tag picks its colour from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TagColorDto {
    /// Red.
    Red,
    /// Orange.
    Orange,
    /// Yellow.
    Yellow,
    /// Green.
    Green,
    /// Blue.
    Blue,
    /// Purple.
    Purple,
    /// Pink.
    Pink,
    /// Teal.
    Teal,
    /// Brown.
    Brown,
    /// Indigo.
    Indigo,
    /// Gray.
    Gray,
}

/// One tag the person created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTagDto {
    /// Stable identifier; names and colours may change, the id does not.
    pub id: String,
    /// The name, unique among tags ignoring case.
    pub name: String,
    /// The colour.
    pub color: TagColorDto,
}

/// A tag and how many entries carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagSummaryDto {
    /// The tag.
    pub tag: FileTagDto,
    /// Entries carrying the tag.
    pub count: u32,
}

/// Every tag in creation order (`GET /api/v1/tags`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListFileTagsResponseDto {
    /// One row per tag.
    pub tags: Vec<TagSummaryDto>,
}

/// Creates a tag (`POST /api/v1/tags`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileTagRequestDto {
    /// The name; trimmed, 1 to 40 characters, unique among tags ignoring case.
    pub name: String,
    /// The colour.
    pub color: TagColorDto,
}

/// Renames and/or recolours a tag (`POST /api/v1/tags/update`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFileTagRequestDto {
    /// The tag.
    pub id: String,
    /// New name, when it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New colour, when it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<TagColorDto>,
}

/// Deletes a tag and takes it off every entry (`POST /api/v1/tags/delete`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteFileTagRequestDto {
    /// The tag.
    pub id: String,
}

/// Asks which tags the given entries carry (`POST /api/v1/tags/entries`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetFileTagsRequestDto {
    /// Entries to look up (at most 5000 per call).
    pub locations: Vec<LocationDto>,
}

/// The tags one entry carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTagsDto {
    /// The entry.
    pub location: LocationDto,
    /// Ids of its tags.
    pub tag_ids: Vec<String>,
}

/// The tagged entries among those asked for; untagged entries are omitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetFileTagsResponseDto {
    /// One row per tagged entry.
    pub tags: Vec<FileTagsDto>,
}

/// Adds or removes one tag on entries (`POST /api/v1/tags/assign`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssignFileTagRequestDto {
    /// Entries to change (at most 5000 per call).
    pub locations: Vec<LocationDto>,
    /// The tag.
    pub tag_id: String,
    /// `true` adds the tag, `false` removes it.
    pub assigned: bool,
}

/// Most entries one tag call accepts.
pub const MAX_TAG_LOCATIONS: usize = 5000;
