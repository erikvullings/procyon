//! Viewing and batch-editing audio tags (task 0538).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// The changes to one file's tags. A field left out stays as it is; `clearFields` removes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioTagChangesDto {
    /// Track title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Track artist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// Album artist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    /// Album title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// Genre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    /// Comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Composer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    /// Release year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    /// Track number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<u32>,
    /// Tracks on the disc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_total: Option<u32>,
    /// Disc number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<u32>,
    /// Discs in the release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_total: Option<u32>,
    /// A new front cover, JPEG or PNG, in base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_base64: Option<String>,
    /// Fields to remove, by their names here; `cover` removes the pictures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear_fields: Vec<String>,
}

/// What an `editAudioTags` operation does to its sources.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioTagEditDto {
    /// Applied to every file.
    #[serde(default)]
    pub common: AudioTagChangesDto,
    /// One entry per source, in order, overriding `common`; empty when all are alike.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub per_file: Vec<AudioTagChangesDto>,
    /// Keep `name.orig` beside each file, which makes the edit undoable.
    #[serde(default)]
    pub backup_original: bool,
}

/// The file whose embedded cover to save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExtractAudioCoverRequestDto {
    /// The audio file.
    pub location: LocationDto,
}

/// Files whose tags to read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadAudioTagsRequestDto {
    /// At most 500 files.
    pub locations: Vec<LocationDto>,
}

/// The tags of one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AudioTagsDto {
    /// The file.
    pub location: LocationDto,
    /// False when it could not be read as audio.
    pub readable: bool,
    /// Track title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Track artist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// Album artist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    /// Album title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// Genre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    /// Comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Composer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    /// Release year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    /// Track number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<u32>,
    /// Tracks on the disc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_total: Option<u32>,
    /// Disc number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<u32>,
    /// Discs in the release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_total: Option<u32>,
    /// Whether a picture is embedded.
    pub has_cover: bool,
}
