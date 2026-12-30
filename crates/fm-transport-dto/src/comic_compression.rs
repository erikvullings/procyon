//! Options of a `compressComics` operation (task 0562), mirroring the `compress_comics` library.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How a resized picture is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ComicResizeModeDto {
    /// The target height in pixels.
    #[default]
    Height,
    /// The width in pixels.
    Width,
    /// The longer side in pixels.
    Largest,
    /// The shorter side in pixels.
    Smallest,
}

/// Picture format written into the archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ComicFormatDto {
    /// WebP, the smallest for photographs.
    #[default]
    Webp,
    /// PNG, lossless.
    Png,
    /// JPEG.
    Jpeg,
}

/// What to do with a two-page spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ComicLandscapeDto {
    /// Keep the spread as one page.
    #[default]
    Keep,
    /// Cut it into two pages.
    Split,
    /// Turn it a quarter turn.
    Rotate,
}

/// Where the compressed archive goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ComicOutputDto {
    /// A new `.cbr` next to the input; the input is left alone.
    #[default]
    Copy,
    /// The result takes the input's place; the input is kept as `<name>_original`.
    Overwrite,
}

/// The name of a copy written by `copy` output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ComicCopyNamingDto {
    /// `<stem> optimized_<format>_q<N>.cbr`.
    #[default]
    Optimized,
    /// `<stem> compressed_q<N>.cbr`.
    Compressed,
}

/// The settings of a `compressComics` operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComicCompressionDto {
    /// Quality for lossy formats, 1-100.
    pub quality: u8,
    /// Pictures are scaled to this height (resize mode `height`).
    pub target_height: u32,
    /// Width or side length for the other resize modes.
    pub max_dimension: u32,
    /// How `targetHeight` or `maxDimension` measure a picture.
    #[serde(default)]
    pub resize_mode: ComicResizeModeDto,
    /// Format of the pictures in the new archive.
    #[serde(default)]
    pub format: ComicFormatDto,
    /// Treatment of two-page spreads.
    #[serde(default)]
    pub landscape: ComicLandscapeDto,
    /// Repack the archive without touching its pictures.
    #[serde(default)]
    pub skip_compression: bool,
    /// Minimum saving, in percent, for a result to be written.
    pub min_savings: f64,
    /// Copy next to the input, or replace it (the original is kept).
    #[serde(default)]
    pub output: ComicOutputDto,
    /// Name of a copy.
    #[serde(default)]
    pub copy_naming: ComicCopyNamingDto,
}
