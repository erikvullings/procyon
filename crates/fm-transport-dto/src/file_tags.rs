//! Wire types for Procyon's own colour tags (task 0330). Separate from macOS Finder tags
//! (`finder_tags`), which are read-only and live in extended attributes.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::location::LocationDto;

/// The fixed tag palette.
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
    /// Gray.
    Gray,
}

/// Asks which colours the given entries carry (`POST /api/v1/tags/colors`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetFileTagsRequestDto {
    /// Entries to look up (at most 5000 per call).
    pub locations: Vec<LocationDto>,
}

/// The colours one entry carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTagsDto {
    /// The entry.
    pub location: LocationDto,
    /// Its colours, in palette order.
    pub colors: Vec<TagColorDto>,
}

/// The tagged entries among those asked for; untagged entries are omitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetFileTagsResponseDto {
    /// One row per tagged entry.
    pub tags: Vec<FileTagsDto>,
}

/// Adds or removes one colour on entries (`POST /api/v1/tags/assign`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssignFileTagRequestDto {
    /// Entries to change (at most 5000 per call).
    pub locations: Vec<LocationDto>,
    /// The colour.
    pub color: TagColorDto,
    /// `true` adds the colour, `false` removes it.
    pub assigned: bool,
}

/// How many entries carry a colour, and its custom name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagSummaryDto {
    /// The colour.
    pub color: TagColorDto,
    /// Custom name, if one was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Entries carrying the colour.
    pub count: u32,
}

/// All palette colours with their counts and names (`GET /api/v1/tags`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListFileTagsResponseDto {
    /// One row per palette colour, in palette order.
    pub tags: Vec<TagSummaryDto>,
}

/// Names or clears the name of a colour (`POST /api/v1/tags/rename`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenameFileTagRequestDto {
    /// The colour.
    pub color: TagColorDto,
    /// New name; absent or blank clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Most entries one tag call accepts.
pub const MAX_TAG_LOCATIONS: usize = 5000;
