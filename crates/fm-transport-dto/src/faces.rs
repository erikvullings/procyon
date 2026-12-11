//! Wire types of face recognition: the optional component, face clusters and their edits
//! (task 0427).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// A face model pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FacePackDto {
    /// YuNet detector and AuraFace v1 recogniser: permissive licences.
    Default,
    /// InsightFace buffalo_l: more accurate, non-commercial research licence.
    HigherAccuracy,
}

/// The licence of one model file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FaceModelLicenceDto {
    /// SPDX identifier or a short description.
    pub identifier: String,
    /// Where the licence text is.
    pub url: String,
    /// The upstream revision the licence was read at.
    pub revision: String,
    /// Restricted to non-commercial research use.
    pub non_commercial: bool,
    /// Whether the entry was checked against the primary LICENSE file. `false` until a release
    /// engineer did.
    pub verified: bool,
}

/// One downloadable model file of a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FaceModelFileDto {
    /// `detector` or `recogniser`.
    pub role: String,
    /// Display name.
    pub name: String,
    /// Approximate download size in bytes.
    pub approximate_bytes: u64,
    /// The file's licence.
    pub licence: FaceModelLicenceDto,
}

/// A pack the person can turn on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FacePackInfoDto {
    /// The pack.
    pub id: FacePackDto,
    /// Display name.
    pub label: String,
    /// Enabling needs an explicit licence acceptance.
    pub requires_licence_acceptance: bool,
    /// Every file has a pinned checksum, so the pack can be downloaded and verified.
    pub installable: bool,
    /// Detector and recogniser.
    pub files: Vec<FaceModelFileDto>,
}

/// A recorded licence acceptance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FaceLicenceAcceptanceDto {
    /// The pack.
    pub pack: FacePackDto,
    /// Who accepted.
    pub user: String,
    /// The licence revision accepted.
    pub licence_revision: String,
    /// When, in milliseconds since the epoch.
    pub accepted_at_ms: i64,
}

/// The state of the optional faces component (`GET /api/v1/faces/component`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FacesComponentStatusDto {
    /// Every pack with its licences.
    pub packs: Vec<FacePackInfoDto>,
    /// The pack the person turned on, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<FacePackDto>,
    /// The pack whose files are installed and verified, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<FacePackDto>,
    /// A removal has not finished.
    pub removal_pending: bool,
    /// The worker has the models loaded (a worker restart may be needed after an install).
    pub worker_ready: bool,
    /// Licence acceptances on record.
    pub licence_acceptances: Vec<FaceLicenceAcceptanceDto>,
    /// Face clusters in the index.
    pub cluster_count: u64,
}

/// Turns the faces component on (`POST /api/v1/faces/component`). The models are downloaded by
/// a separate call after this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnableFacesRequestDto {
    /// The pack to turn on.
    pub pack: FacePackDto,
    /// The person accepts the pack's licence (required when the pack says so).
    #[serde(default)]
    pub accept_licence: bool,
}

/// What removing the component did (`DELETE /api/v1/faces/component`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemoveFacesResponseDto {
    /// The worker confirmed the deletion of every face vector. When `false` the deletions stay
    /// queued and are retried at the next photo job.
    pub worker_data_erased: bool,
}

/// One cluster of faces for the people list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FaceClusterDto {
    /// Cluster id.
    pub id: i64,
    /// The name the person gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A name the XMP regions of its faces suggest; never applied without the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_name: Option<String>,
    /// Faces in the cluster.
    pub face_count: u64,
    /// Photos the faces are in.
    pub photo_count: u64,
    /// Faces to show, best detections first; fetch each crop by id.
    pub sample_face_ids: Vec<String>,
}

/// Lists clusters (`POST /api/v1/faces/clusters/list`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListFaceClustersRequestDto {
    /// Zero-based offset.
    #[serde(default)]
    pub offset: u32,
    /// Page size, clamped to 1 through 200.
    #[serde(default)]
    pub limit: Option<u32>,
}

/// A page of clusters, largest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FaceClusterPageDto {
    /// The clusters.
    pub clusters: Vec<FaceClusterDto>,
    /// Clusters in total.
    pub total: u64,
}

/// Names a cluster (`POST /api/v1/faces/clusters/name`); a missing or empty name clears it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NameFaceClusterRequestDto {
    /// The cluster.
    pub cluster_id: i64,
    /// The name; applies to every face of the cluster.
    #[serde(default)]
    pub name: Option<String>,
}

/// Merges clusters into one (`POST /api/v1/faces/clusters/merge`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MergeFaceClustersRequestDto {
    /// The cluster that stays (and keeps its name, else takes the first named source's).
    pub target_id: i64,
    /// Clusters merged into it.
    pub source_ids: Vec<i64>,
}

/// Moves faces out of a cluster into a new one (`POST /api/v1/faces/clusters/split`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SplitFaceClusterRequestDto {
    /// The cluster to split.
    pub cluster_id: i64,
    /// Faces that move (at most 500).
    pub face_ids: Vec<String>,
}

/// The cluster a split created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SplitFaceClusterResponseDto {
    /// The new cluster.
    pub cluster_id: i64,
}

/// Rejects faces ("not a face") or a whole cluster (`POST /api/v1/faces/reject`). Exactly one of
/// the two is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RejectFacesRequestDto {
    /// Faces to reject (at most 500).
    #[serde(default)]
    pub face_ids: Vec<String>,
    /// A cluster to reject with all its faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_id: Option<i64>,
}

/// How many faces a rejection changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RejectFacesResponseDto {
    /// Faces rejected.
    pub rejected: u64,
}

/// Where a face is (`GET /api/v1/faces/{faceId}`), to open its photo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FaceDetailDto {
    /// The face.
    pub face_id: String,
    /// The photo it is in.
    pub location: LocationDto,
    /// Its cluster, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_id: Option<i64>,
    /// Left edge of the box, 0 to 1 of the image width.
    pub x: f32,
    /// Top edge, 0 to 1 of the image height.
    pub y: f32,
    /// Width, 0 to 1.
    pub width: f32,
    /// Height, 0 to 1.
    pub height: f32,
    /// The name of the XMP region the face overlaps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xmp_name: Option<String>,
}
