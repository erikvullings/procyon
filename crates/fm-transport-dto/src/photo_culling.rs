//! Culling: star ratings, pick/reject flags and colour labels (task 0518).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// The pick state of a photo. `reject` is stored as `xmp:Rating` -1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoFlagDto {
    /// Neither picked nor rejected.
    #[default]
    None,
    /// Picked.
    Pick,
    /// Rejected.
    Reject,
}

/// A colour label, stored as `xmp:Label`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoColorLabelDto {
    /// No label (or one this application does not know).
    #[default]
    None,
    /// `Red`.
    Red,
    /// `Yellow`.
    Yellow,
    /// `Green`.
    Green,
    /// `Blue`.
    Blue,
}

/// What a `cullPhotos` operation changes; an absent field is left alone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhotoCullingChangeDto {
    /// Stars, 0 to 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    /// Pick, reject, or neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<PhotoFlagDto>,
    /// Colour label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<PhotoColorLabelDto>,
}

/// The culling values of one photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoCullingDto {
    /// The photo.
    pub location: LocationDto,
    /// Stars, 0 (unrated) to 5.
    pub rating: u8,
    /// Pick state.
    pub flag: PhotoFlagDto,
    /// Colour label.
    pub label: PhotoColorLabelDto,
    /// The photo or its sidecar could not be read, so the values are unknown.
    #[serde(default)]
    pub unreadable: bool,
}

/// Photos whose culling values are wanted (at most 200).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadPhotoCullingRequestDto {
    /// The photos.
    pub locations: Vec<LocationDto>,
}

/// Culling values, in the order of the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadPhotoCullingResponseDto {
    /// One entry per requested photo.
    pub items: Vec<PhotoCullingDto>,
}
