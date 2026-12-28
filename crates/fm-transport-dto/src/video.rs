//! Video playback beyond the web view's codecs (task 0519).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// Asks what a video file holds.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DescribeVideoRequestDto {
    /// The video file.
    pub location: LocationDto,
}

/// The kind of a track in a video file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum VideoTrackKindDto {
    /// Pictures.
    Video,
    /// Sound.
    Audio,
    /// Text inside the file.
    Subtitle,
}

/// The codec family the player checks support for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum VideoCodecDto {
    /// H.264.
    H264,
    /// HEVC.
    Hevc,
    /// VP9.
    Vp9,
    /// AV1.
    Av1,
    /// AAC.
    Aac,
    /// Opus.
    Opus,
    /// AC-3.
    Ac3,
    /// E-AC-3.
    Eac3,
    /// MP3.
    Mp3,
    /// FLAC.
    Flac,
    /// Anything that cannot be played from here.
    Other,
}

/// One track.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoTrackDto {
    /// Stable within the file.
    pub id: u32,
    /// What it holds.
    pub kind: VideoTrackKindDto,
    /// Codec family.
    pub codec: VideoCodecDto,
    /// The codec's name for people.
    pub codec_name: String,
    /// RFC 6381 codec string; absent when the track cannot be put into MP4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec_string: Option<String>,
    /// Language tag, when stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Track title, when stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Marked as default in the file.
    pub default: bool,
    /// The system `ffmpeg` can turn this audio into AAC.
    pub transcodable: bool,
}

/// A selectable subtitle: a text track in the file or a file next to it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoSubtitleDto {
    /// What to show in the menu.
    pub label: String,
    /// Language tag, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Set for a track inside the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<u32>,
    /// Set for a subtitle file next to the video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<LocationDto>,
}

/// What a video file holds.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoDescriptionDto {
    /// The file can be repackaged: fragments may be requested.
    pub remuxable: bool,
    /// Length in seconds; 0 when unknown.
    pub duration_seconds: f64,
    /// Start time in seconds of every fragment.
    pub fragment_starts: Vec<f64>,
    /// Tracks, in file order; empty when the container is not read.
    pub tracks: Vec<VideoTrackDto>,
    /// Subtitles inside and next to the file.
    pub subtitles: Vec<VideoSubtitleDto>,
}

/// Asks for one subtitle as WebVTT; exactly one of `trackId` and `sidecar` is set.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadVideoSubtitleRequestDto {
    /// The video file.
    pub location: LocationDto,
    /// A track inside the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<u32>,
    /// A subtitle file next to the video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<LocationDto>,
}

/// A subtitle document.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoSubtitleDocumentDto {
    /// WebVTT text.
    pub vtt: String,
}
