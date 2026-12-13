//! Wire types of the photo annotation job, its index and photo search (task 0425).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::LocationDto;

/// Starts a photo annotation job (`POST /api/v1/photo-jobs`) or estimates one
/// (`POST /api/v1/photo-estimates`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRootRequestDto {
    /// The folder, walked with everything below it. It must be consented by the semantic library.
    pub root: LocationDto,
    /// Also describe photos that have no description with the vision model of the chat role
    /// (task 0426). Off unless asked: a photo is only handed to a model on request.
    #[serde(default)]
    pub captions: bool,
}

/// Identifies a started photo job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartPhotoJobResponseDto {
    /// The job, used to read progress and failures and to cancel.
    pub job_id: Uuid,
}

/// Where an estimate's speed came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoEstimateBasisDto {
    /// Timings of earlier jobs.
    PreviousRuns,
    /// A few photos were timed just now.
    Sample,
    /// Nothing to measure from.
    Unknown,
}

/// Why a stage cannot run; clients localise it by variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoUnavailableReasonDto {
    /// Visual search needs an EmbeddingGemma 2 library with image embeddings. XMP import and
    /// captions (as text) still work on an E5 library.
    NeedsGemmaImageLibrary,
    /// Captions need a vision-capable model in the chat role: none is assigned, or its model
    /// cannot read images.
    NeedsVisionModel,
    /// The caption model is on a remote endpoint that the person has not allowed to receive
    /// photos yet; nothing was sent.
    RemoteModelNeedsConsent,
    /// Face recognition is on, but the semantic worker has no face models loaded.
    FacesUnavailable,
    /// Another reason; see `detail`.
    Other,
}

/// A stage that cannot run, with the reason code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoUnavailableStageDto {
    /// The stage id (`import-xmp`, `image-embedding`, ...).
    pub stage: String,
    /// The reason code.
    pub reason: PhotoUnavailableReasonDto,
    /// English text for [`PhotoUnavailableReasonDto::Other`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What a run over a folder would take (`POST /api/v1/photo-estimates`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoEstimateDto {
    /// Folders listed.
    pub folders: u64,
    /// Photos found.
    pub photos: u64,
    /// Photos with nothing left to do.
    pub already_done: u64,
    /// Photos a run would process.
    pub pending: u64,
    /// The dry listing stopped early because of its photo budget.
    pub truncated: bool,
    /// Expected photos per hour, once measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photos_per_hour: Option<f64>,
    /// Expected seconds for the pending photos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_seconds: Option<u64>,
    /// Where the speed came from.
    pub basis: PhotoEstimateBasisDto,
    /// Stages found unavailable.
    pub unavailable_stages: Vec<PhotoUnavailableStageDto>,
}

/// How a job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoJobStatusDto {
    /// Still walking.
    Running,
    /// Every folder was walked.
    Completed,
    /// Stopped on request; a new job resumes.
    Cancelled,
}

/// Successful runs of one stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoStageRunsDto {
    /// The stage id.
    pub stage: String,
    /// Successful runs.
    pub runs: u64,
}

/// Time a stage took over its successful runs (runs overlap when photos run concurrently).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoStageTimingDto {
    /// The stage id.
    pub stage: String,
    /// Successful runs.
    pub runs: u64,
    /// Milliseconds of all runs added up.
    pub total_millis: u64,
    /// Mean milliseconds of one run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_millis: Option<u64>,
    /// Photos per hour this stage alone manages one at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_photos_per_hour: Option<f64>,
}

/// A snapshot of a photo job (`GET /api/v1/photo-jobs/{jobId}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoJobProgressDto {
    /// The job.
    pub job_id: Uuid,
    /// Running, completed or cancelled.
    pub status: PhotoJobStatusDto,
    /// Photos seen so far.
    pub discovered: u64,
    /// Photos with nothing left to do.
    pub skipped_unchanged: u64,
    /// Photos put through the pipeline, including failed ones.
    pub processed: u64,
    /// Photos for which a stage failed.
    pub failed: u64,
    /// Photos that arrived with XMP annotations (imported, not generated).
    pub xmp_imported: u64,
    /// Photos removed from the index because they vanished.
    pub removed: u64,
    /// Folders not entered for lack of consent.
    pub skipped_folders: u64,
    /// Runs per stage.
    pub stage_runs: Vec<PhotoStageRunsDto>,
    /// Time per stage, measured at runtime on this machine.
    pub stage_timings: Vec<PhotoStageTimingDto>,
    /// Stages that could not run, with the reason code.
    pub unavailable_stages: Vec<PhotoUnavailableStageDto>,
    /// Processing speed, once there is something to measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photos_per_hour: Option<f64>,
    /// Seconds left for the photos found so far; grows while the walk still discovers photos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_remaining_seconds: Option<u64>,
    /// Photos still waiting for their caption, favourites first (0 when captions are off).
    pub captions_pending: u64,
    /// Captions this run set out to make; with `captions_pending`, the caption progress.
    pub captions_total: u64,
}

/// A photo or folder that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoFailureDto {
    /// The photo or folder.
    pub location: LocationDto,
    /// The stage, absent for a listing failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// What went wrong.
    pub message: String,
}

/// A page of job failures (`GET /api/v1/photo-jobs/{jobId}/failures`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoFailuresPageDto {
    /// The job.
    pub job_id: Uuid,
    /// Requested offset.
    pub offset: u64,
    /// Page size after clamping.
    pub limit: u16,
    /// Failures recorded so far.
    pub total: u64,
    /// Whether more follow.
    pub has_more: bool,
    /// This page.
    pub failures: Vec<PhotoFailureDto>,
}

/// Where an indexed value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoFieldSourceDto {
    /// Imported from an XMP sidecar or an embedded XMP packet; authoritative.
    Xmp,
    /// Produced by this application.
    Generated,
}

/// A text value with its provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourcedTextDto {
    /// The value.
    pub value: String,
    /// Where it came from.
    pub source: PhotoFieldSourceDto,
}

/// What an MWG region marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoRegionKindDto {
    /// A person's face.
    Face,
    /// A pet.
    Pet,
    /// The focus point.
    Focus,
    /// A bar code.
    BarCode,
    /// Anything else.
    Other,
}

/// A face (or other) region with its provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRegionDto {
    /// The label, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What it marks.
    pub kind: PhotoRegionKindDto,
    /// Centre x as a fraction of the width.
    pub x: f64,
    /// Centre y as a fraction of the height.
    pub y: f64,
    /// Width as a fraction of the width.
    pub w: f64,
    /// Height as a fraction of the height.
    pub h: f64,
    /// Where it came from.
    pub source: PhotoFieldSourceDto,
}

/// How a generated value was produced (task 0433).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoGenerationMethodDto {
    /// A vision model looked at the photo.
    Model,
    /// The photo's embedding was compared with a label's.
    ZeroShot,
    /// Copied from a near-duplicate photo that has a description.
    Reused,
}

/// Method and score of a generated tag (task 0433). Tags without an entry came from the caption
/// model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoTagOriginDto {
    /// The tag text; equals a value of `tags`.
    pub tag: String,
    /// How it was produced.
    pub method: PhotoGenerationMethodDto,
    /// Cosine similarity of the photo and the label, when scored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
}

/// Where a generated description came from (task 0433). A generated description without an origin
/// was written by the caption model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoDescriptionOriginDto {
    /// How it was produced.
    pub method: PhotoGenerationMethodDto,
    /// For a reused description, the photo it was copied from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<LocationDto>,
}

/// Everything the index holds for one photo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRecordDto {
    /// The photo.
    pub location: LocationDto,
    /// The caption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<PhotoSourcedTextDto>,
    /// Keywords.
    pub tags: Vec<PhotoSourcedTextDto>,
    /// Hierarchical keyword paths.
    pub hierarchical_tags: Vec<PhotoSourcedTextDto>,
    /// Names of the people in the image.
    pub persons: Vec<PhotoSourcedTextDto>,
    /// Face regions.
    pub faces: Vec<PhotoRegionDto>,
    /// Method and score of the zero-shot tags among `tags`.
    #[serde(default)]
    pub tag_origins: Vec<PhotoTagOriginDto>,
    /// How a generated description was produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_origin: Option<PhotoDescriptionOriginDto>,
    /// Where the photo came from, when it is classified (task 0431).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PhotoSourceEntryDto>,
}

/// Takes reused captions off photos so a real caption is made for them
/// (`POST /api/v1/photo-caption-resets`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoCaptionResetRequestDto {
    /// The photos; those without a reused caption are ignored.
    pub locations: Vec<LocationDto>,
}

/// How many photos lost their reused caption and are queued for a real one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoCaptionResetResponseDto {
    /// Photos reset.
    pub reset: u64,
}

/// The photos to read in one call of `POST /api/v1/photo-briefs`, bounded by the application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoBriefsRequestDto {
    /// The photos, in any order.
    pub locations: Vec<LocationDto>,
}

/// What the index holds for one photo, without faces or sources: what grouping needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoBriefDto {
    /// The photo.
    pub location: LocationDto,
    /// The tags, as the index holds them.
    pub tags: Vec<String>,
    /// The caption, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// The capture time in epoch milliseconds (EXIF `DateTimeOriginal`, else the file's
    /// modification time), when the index knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_at_ms: Option<i64>,
    /// Where the photo was taken, when its EXIF GPS tags are complete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gps: Option<PhotoGpsDto>,
}

/// A GPS position in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoGpsDto {
    /// Degrees north (negative is south).
    pub latitude: f64,
    /// Degrees east (negative is west).
    pub longitude: f64,
}

/// The photos to group and how (`POST /api/v1/photo-clusters`). Each photo becomes one feature
/// vector: its image vector times `imageWeight`, its tags (bag of the most common tags, unit
/// length) times `tagWeight`, and its capture time scaled to `0..1` over the selection times
/// `timeWeight`, and its GPS position as a unit vector on the sphere times `locationWeight` (zero when
/// it has none); photos without a time sit in the middle. A weight of 0 leaves a part out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoClustersRequestDto {
    /// The photos, at most 5000; photos the index does not hold are left out.
    pub locations: Vec<LocationDto>,
    /// Fewest clusters to try.
    pub min_clusters: u32,
    /// Most clusters to try; the best by silhouette wins.
    pub max_clusters: u32,
    /// Weight of what the picture shows (default 1).
    pub image_weight: f32,
    /// Weight of the tags (default 0.5).
    pub tag_weight: f32,
    /// Weight of the capture time (default 0.5); nearby dates are close.
    pub time_weight: f32,
    /// Weight of the GPS position (default 0.5), as a point on the sphere: nearby places are
    /// close, also across the antimeridian. Photos without GPS keep no position.
    pub location_weight: f32,
}

/// One photo on the 2D cluster map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoClusterPointDto {
    /// The photo.
    pub location: LocationDto,
    /// Map x in `[-1, 1]`.
    pub x: f32,
    /// Map y in `[-1, 1]`.
    pub y: f32,
    /// Its cluster, 0-based.
    pub cluster: u32,
}

/// One group of related photos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoClusterDto {
    /// 0-based; matches `PhotoClusterPointDto::cluster`.
    pub index: u32,
    /// Photos in the cluster.
    pub size: u32,
    /// The member nearest the cluster's centre.
    pub representative: LocationDto,
    /// The most common tags of the members, most common first.
    pub top_tags: Vec<String>,
}

/// The answer to a clustering request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoClustersResponseDto {
    /// The clusters, by index.
    pub clusters: Vec<PhotoClusterDto>,
    /// One point per clustered photo.
    pub points: Vec<PhotoClusterPointDto>,
    /// Requested photos that were not clustered (not indexed, or without an image vector).
    pub skipped: u32,
}

/// The briefs of the photos the index holds; photos it does not hold are left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoBriefsResponseDto {
    /// One brief per indexed photo, in request order.
    pub briefs: Vec<PhotoBriefDto>,
}

/// Asks what the index holds for a photo, or forgets a folder (`POST /api/v1/photo-records`,
/// `POST /api/v1/photo-exclusions`). The location travels in the body, never in the URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoLocationRequestDto {
    /// The photo, or for an exclusion the folder.
    pub location: LocationDto,
}

/// The index entry of a photo, absent when it is not indexed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRecordResponseDto {
    /// The record, absent when the photo is not indexed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<PhotoRecordDto>,
}

/// Result of forgetting a folder's photo data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoExclusionResponseDto {
    /// Photos removed from the index.
    pub removed: u64,
}

/// A text-to-photo search (`POST /api/v1/photo-searches`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSearchRequestDto {
    /// The words to find photos for.
    pub query: String,
    /// Most hits; clamped to 1 through 200.
    #[serde(default)]
    pub limit: Option<u32>,
}

/// One photo found by a search. Photo hits are a distinct type from document evidence: their
/// scores come from another vector space and are not comparable with document scores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSearchHitDto {
    /// The photo.
    pub location: LocationDto,
    /// Cosine similarity of query and photo.
    pub score: f64,
}

/// The hits of a photo search, best first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSearchResponseDto {
    /// The photos.
    pub hits: Vec<PhotoSearchHitDto>,
}

/// Lists the sidecars whose photo is gone below a folder (`POST /api/v1/photo-orphans`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoOrphansRequestDto {
    /// The folder; its subfolders are included.
    pub root: LocationDto,
    /// Zero-based offset into the sorted list.
    #[serde(default)]
    pub offset: u64,
    /// Page size, clamped to 1 through 500.
    #[serde(default)]
    pub limit: Option<u16>,
}

/// A page of orphaned sidecars: files the index knows had a photo, which is no longer there.
/// Nothing is deleted automatically; the person confirms a normal delete job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoOrphansPageDto {
    /// All orphans below the folder.
    pub total: u64,
    /// The page.
    pub orphans: Vec<LocationDto>,
}

/// Where a photo came from (task 0431).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoSourceDto {
    /// Taken with a camera or phone camera.
    Camera,
    /// A screen capture.
    Screenshot,
    /// Received through a messaging app (WhatsApp, Telegram, Signal, ...).
    Messaging,
    /// Saved from an editor or an export.
    EditedExported,
    /// No telling evidence, or conflicting evidence.
    Unknown,
}

/// A rule that decided a photo's source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceEvidenceDto {
    /// The rule's name, such as `name-whatsapp-android`.
    pub rule: String,
    /// Whether the rule proves the source alone; weak rules count only together.
    pub strong: bool,
}

/// A classified photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceEntryDto {
    /// The photo.
    pub location: LocationDto,
    /// Where it came from.
    pub source: PhotoSourceDto,
    /// The rules that decided it.
    pub evidence: Vec<PhotoSourceEvidenceDto>,
    /// The version of the rule table that decided it.
    pub rule_version: u32,
    /// File size in bytes, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// When the photo was taken or last modified, in milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<i64>,
    /// The person marked it "this is mine" for this source: it is left out of that source's lists.
    pub mine: bool,
}

/// Which photos a source query matches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceFilterDto {
    /// Only these sources; empty means every source.
    #[serde(default)]
    pub sources: Vec<PhotoSourceDto>,
    /// Only photos in this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<LocationDto>,
    /// With a folder: include its subfolders.
    #[serde(default)]
    pub recursive: bool,
    /// Only photos at or after this time, in milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_ms: Option<i64>,
    /// Only photos before this time, in milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_ms: Option<i64>,
    /// Include photos marked "this is mine" (left out by default).
    #[serde(default)]
    pub include_mine: bool,
}

/// Lists photos by source, newest first (`POST /api/v1/photo-source-queries`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceQueryRequestDto {
    /// What to match.
    pub filter: PhotoSourceFilterDto,
    /// Zero-based offset into the matches.
    #[serde(default)]
    pub offset: u64,
    /// Most entries to return; clamped to 1 through 500 (default 100).
    #[serde(default)]
    pub limit: Option<u32>,
}

/// A page of a source query, with totals over everything that matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourcePageDto {
    /// The page, newest first.
    pub entries: Vec<PhotoSourceEntryDto>,
    /// Photos that matched in all.
    pub total_count: u64,
    /// Their size in bytes (photos of unknown size count as 0): for the delete confirmation.
    pub total_size_bytes: u64,
    /// The offset of this page.
    pub offset: u64,
    /// Whether more matches follow this page.
    pub has_more: bool,
}

/// Every photo a filter matches, for "select all messaging photos in this folder"
/// (`POST /api/v1/photo-source-selections`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceSelectionRequestDto {
    /// What to match.
    pub filter: PhotoSourceFilterDto,
}

/// The photos a selection matched: feed them to the normal delete operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceSelectionDto {
    /// The matching photos (at most 5000), newest first.
    pub locations: Vec<LocationDto>,
    /// Photos that matched in all.
    pub total_count: u64,
    /// Their size in bytes.
    pub total_size_bytes: u64,
    /// More photos matched than `locations` holds.
    pub truncated: bool,
}

/// Marks photos "this is mine" (a false positive of their source) or takes the mark off
/// (`POST /api/v1/photo-source-marks`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceMarkRequestDto {
    /// The photos.
    pub locations: Vec<LocationDto>,
    /// `true` marks them, `false` takes the mark off.
    pub mine: bool,
}

/// How many photos a mark request changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSourceMarkResponseDto {
    /// Photos whose mark changed (unclassified photos are ignored).
    pub changed: u64,
}
