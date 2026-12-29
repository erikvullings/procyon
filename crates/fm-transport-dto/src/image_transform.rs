//! Batch image transforms (task 0536).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A quarter turn or mirroring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageTurnDto {
    /// 90 degrees clockwise.
    Clockwise,
    /// 180 degrees.
    Half,
    /// 90 degrees anticlockwise.
    Anticlockwise,
    /// Mirror left to right.
    FlipHorizontal,
    /// Mirror top to bottom.
    FlipVertical,
}

/// What a resize value measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageResizeModeDto {
    /// The longer side, in pixels.
    LongestSide,
    /// The width, in pixels.
    Width,
    /// The height, in pixels.
    Height,
    /// A percentage of the current size.
    Percent,
}

/// A resize that keeps the aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageResizeDto {
    /// What `value` measures.
    pub mode: ImageResizeModeDto,
    /// Pixels or percent.
    pub value: u32,
    /// Leave pictures that are already small enough alone.
    #[serde(default)]
    pub only_shrink: bool,
}

/// An output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageFormatDto {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// Lossless WebP.
    Webp,
    /// TIFF.
    Tiff,
    /// AVIF, always sRGB.
    Avif,
    /// HEIC; only where the host reports `heicImages`.
    Heic,
}

/// How colours are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageColorDto {
    /// Convert to sRGB.
    Srgb,
    /// Keep the profile, where the output format can carry one.
    Keep,
}

/// What a rotation of the pixels does with a JPEG that cannot be turned without loss.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageUnalignedDto {
    /// Decode, turn and encode again.
    #[default]
    Reencode,
    /// Leave the picture data alone and only record the orientation.
    OrientationTag,
}

/// What happens to the metadata.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageMetadataPolicyDto {
    /// Keep it.
    #[default]
    Keep,
    /// Keep it but the GPS position.
    RemoveLocation,
    /// Remove everything but the listed fields.
    Strip,
}

/// Metadata that can survive stripping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageKeptFieldDto {
    /// Copyright notice.
    Copyright,
    /// Author.
    Author,
    /// Capture time.
    DateTaken,
}

/// What a `transformImages` operation does with each picture. Results are new files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageTransformDto {
    /// Rotate or mirror.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<ImageTurnDto>,
    /// Turn a rotated picture's pixels instead of only recording its orientation; without loss
    /// for JPEGs whose size allows it.
    #[serde(default)]
    pub rotate_pixels: bool,
    /// For a JPEG that cannot be turned without loss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unaligned: Option<ImageUnalignedDto>,
    /// Scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize: Option<ImageResizeDto>,
    /// Convert; absent keeps the source's format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ImageFormatDto>,
    /// Colour handling; absent converts to sRGB when the format changes and keeps otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<ImageColorDto>,
    /// JPEG, AVIF and HEIC quality, 1 to 100.
    pub quality: u8,
    /// Metadata handling.
    #[serde(default)]
    pub metadata: ImageMetadataPolicyDto,
    /// Fields kept by `strip`.
    #[serde(default)]
    pub keep: Vec<ImageKeptFieldDto>,
    /// Added to each name before the extension, for example `-small`.
    #[serde(default)]
    pub suffix: String,
}
