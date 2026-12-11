//! Wire types of the opt-in write-back of photo annotations (task 0428).
//!
//! The person selects photos, previews what would be written where (`POST
//! /api/v1/photo-write-back-previews`), and starts a normal operation of kind
//! `writeBackPhotoAnnotations` (`POST /api/v1/photo-write-backs`); progress, cancellation and undo
//! then use the operations API with the returned operation.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{LocationDto, OperationDto, PhotoGenerationMethodDto};

/// Where the annotations are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoWriteBackTargetDto {
    /// An XMP sidecar next to the photo. The default: the photo is not touched.
    #[default]
    Sidecar,
    /// The XMP packet inside the image file (JPEG, TIFF, WebP; never RAW). The whole file is
    /// rewritten, and on a cloud drive it is uploaded again in full and counts against the quota.
    Embedded,
    /// The provider's own description property (OneDrive Personal only). Description only.
    ProviderDescription,
}

/// How a new sidecar is named. An existing sidecar is always written in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoSidecarNamingDto {
    /// `photo.jpg.xmp`: unambiguous when `photo.jpg` and `photo.cr2` share a folder (digiKam,
    /// darktable, ExifTool). The default.
    #[default]
    PhotoNameXmp,
    /// `photo.xmp`: the Adobe Lightroom / Camera Raw convention.
    StemXmp,
}

/// What to write and where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackOptionsDto {
    /// The target.
    #[serde(default)]
    pub target: PhotoWriteBackTargetDto,
    /// Also write generated tags. Off unless asked; the caption and the names the person
    /// confirmed are always candidates.
    #[serde(default)]
    pub include_generated_tags: bool,
    /// Skip zero-shot tags scored below this similarity (only with `includeGeneratedTags`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_tag_score: Option<f32>,
    /// Naming of a sidecar that does not exist yet.
    #[serde(default)]
    pub sidecar_naming: PhotoSidecarNamingDto,
    /// Keep a `.orig` copy of the file that is replaced, which makes the write undoable. Default:
    /// on for sidecars, off for embedded writes (a copy of the whole photo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_backup: Option<bool>,
    /// The person read the embedded-write warning (quota, full re-upload). Required for
    /// `embedded` on a cloud drive.
    #[serde(default)]
    pub accept_embedded_warning: bool,
}

/// Which annotation field a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoWriteBackFieldKindDto {
    /// The caption.
    Description,
    /// A keyword.
    Tag,
    /// A hierarchical keyword path.
    HierarchicalTag,
    /// A person confirmed by name.
    Person,
    /// A named face region.
    Face,
}

/// One value that would be written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackFieldDto {
    /// The field.
    pub field: PhotoWriteBackFieldKindDto,
    /// The value (for a face: the person's name).
    pub value: String,
    /// How a generated value was produced; `None` for a person-confirmed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<PhotoGenerationMethodDto>,
}

/// Whether a photo can be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoWriteBackStatusDto {
    /// There is something to add.
    Ready,
    /// The target already has everything (or the index has nothing to write).
    NothingToWrite,
    /// The target cannot be used for this photo; see `refusal`.
    Refused,
}

/// Why a photo is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoWriteBackRefusalDto {
    /// The photo is not in the index (run the photo job first).
    NotIndexed,
    /// A RAW file: embedded XMP is never written into one.
    RawNotEmbeddable,
    /// The image format cannot carry embedded XMP in this writer.
    FormatUnsupported,
    /// The provider has no description property.
    DescriptionUnsupported,
    /// The provider has the property, but not for this account type (OneDrive work or school).
    DescriptionNotForThisAccount,
    /// The location cannot be written (read-only provider, archive).
    NotWritable,
    /// The existing sidecar is not valid XMP and is left alone.
    SidecarUnusable,
    /// Embedded writes on a cloud drive need `acceptEmbeddedWarning`.
    EmbeddedWarningNotAccepted,
}

/// Something the person should know before writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoWriteBackWarningDto {
    /// The photo file is rewritten and, on a cloud drive, uploaded again in full (quota).
    CloudReupload,
    /// Face regions are skipped: the image size could not be read.
    FacesSkippedNoImageSize,
    /// The sidecar changed since the index read it; it is read again and merged when written.
    SidecarChangedSinceRead,
}

/// What would happen to one photo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackPhotoDto {
    /// The photo.
    pub photo: LocationDto,
    /// The file that is written: the sidecar (existing or to be created), the photo itself, or
    /// the photo for the provider description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_location: Option<LocationDto>,
    /// Whether the sidecar already exists.
    pub target_exists: bool,
    /// Ready, nothing to write, or refused.
    pub status: PhotoWriteBackStatusDto,
    /// Why it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<PhotoWriteBackRefusalDto>,
    /// The values that would be added.
    pub fields: Vec<PhotoWriteBackFieldDto>,
    /// Fields the target already has, which stay as they are.
    pub kept_fields: Vec<PhotoWriteBackFieldKindDto>,
    /// Fields an earlier write-back already wrote.
    pub already_written: Vec<PhotoWriteBackFieldKindDto>,
    /// Warnings.
    pub warnings: Vec<PhotoWriteBackWarningDto>,
}

/// Previews a write-back (`POST /api/v1/photo-write-back-previews`) or starts it (`POST
/// /api/v1/photo-write-backs`). Always an explicit selection of photos, never a folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackRequestDto {
    /// The selected photos (at most 5,000).
    pub photos: Vec<LocationDto>,
    /// What and where.
    pub options: PhotoWriteBackOptionsDto,
}

/// The preview of a write-back, one entry per requested photo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackPreviewDto {
    /// One entry per photo, in request order.
    pub photos: Vec<PhotoWriteBackPhotoDto>,
}

/// A started write-back: a normal operation (progress, cancel and undo through the operations API)
/// and the photos that were left out of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartPhotoWriteBackResponseDto {
    /// The operation; `null` when no photo had anything to write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<OperationDto>,
    /// The photos that are not part of it (nothing to write, or refused), with the reason.
    pub left_out: Vec<PhotoWriteBackPhotoDto>,
}

/// A face region to write: a named face, centre-based and normalised.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackRegionDto {
    /// The person's name.
    pub name: String,
    /// Centre x as a fraction of the width.
    pub x: f64,
    /// Centre y as a fraction of the height.
    pub y: f64,
    /// Width as a fraction of the width.
    pub w: f64,
    /// Height as a fraction of the height.
    pub h: f64,
}

/// The fields to add to one photo, as the operation carries them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackAdditionsDto {
    /// A caption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Keywords.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Hierarchical keyword paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hierarchical_tags: Vec<String>,
    /// People confirmed by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub persons: Vec<String>,
    /// Width and height of the (upright) image, needed for `regions`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_width: Option<u32>,
    /// Height of the (upright) image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_height: Option<u32>,
    /// Named face regions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<PhotoWriteBackRegionDto>,
}

/// One photo of a `writeBackPhotoAnnotations` operation; its source is the photo itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackItemDto {
    /// The photo.
    pub photo: LocationDto,
    /// The sidecar to write: the existing one, or the one to create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<LocationDto>,
    /// What to add; the executor adds only what the target lacks at write time.
    pub additions: PhotoWriteBackAdditionsDto,
}

/// The payload of a `writeBackPhotoAnnotations` operation request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoWriteBackOperationDto {
    /// Where to write.
    pub target: PhotoWriteBackTargetDto,
    /// Keep a `.orig` copy of what is replaced (makes the write undoable).
    #[serde(default)]
    pub keep_backup: bool,
    /// One entry per source, in source order.
    pub items: Vec<PhotoWriteBackItemDto>,
}
