//! Shared watched-folder organizer commands and views.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::LocationDto;

/// One ordered rule. Every supplied criterion must match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilingRule {
    /// Extension without the leading dot.
    pub extension: Option<String>,
    /// Exact MIME type.
    pub content_type: Option<String>,
    /// Minimum file size.
    pub minimum_bytes: Option<u64>,
    /// Immediate destination folder name.
    pub folder: String,
}

/// A reviewed assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApprovedMove {
    /// Original file.
    pub source: LocationDto,
    /// File version captured during preview.
    pub version: Option<FileVersion>,
    /// Immediate destination folder name.
    pub folder: String,
}

/// Listing evidence used to detect changes between scan and approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileVersion {
    /// Provider entry identifier.
    pub entry_id: Uuid,
    /// Size seen during scan.
    pub size: Option<u64>,
    /// Modification timestamp seen during scan.
    pub modified_at: Option<DateTime<Utc>>,
}

/// A destination and the content it should receive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilingDestination {
    /// Immediate destination folder name.
    pub folder: String,
    /// Editable description of the content that belongs there.
    pub description: String,
}

/// Content classification settings for a single watched folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilingClassification {
    /// Destinations eligible for content classification.
    pub destinations: Vec<FilingDestination>,
    /// Prefer the configured embeddings role over chat.
    pub use_embeddings: bool,
    /// Allow automatic excerpts to be sent to a cloud endpoint.
    pub allow_cloud: bool,
}

/// Requests handled by the watched-folder capability.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(missing_docs)]
pub enum OrganizerRequest {
    List,
    Preview {
        root: LocationDto,
    },
    Collect {
        #[serde(rename = "jobId")]
        job_id: Uuid,
    },
    Cancel {
        #[serde(rename = "jobId")]
        job_id: Uuid,
    },
    Save {
        root: LocationDto,
        #[serde(rename = "delayHours")]
        delay_hours: u16,
        paused: bool,
        rules: Vec<FilingRule>,
        approved: Vec<ApprovedMove>,
        #[serde(default)]
        classification: Option<FilingClassification>,
    },
    Remove {
        root: LocationDto,
    },
}

/// A pending or failed assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilingStatus {
    /// Original file and destination.
    pub assignment: ApprovedMove,
    /// Earliest eligible filing time.
    pub due_at: DateTime<Utc>,
    /// Operation identifier while the assignment is being filed.
    pub operation_id: Option<Uuid>,
    /// Filing failure, when applicable.
    pub error: Option<String>,
    /// How this assignment was chosen.
    #[serde(default)]
    pub reason: Option<String>,
}

/// An arrival left in its source folder for review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilingReview {
    /// File that could not safely be routed.
    pub source: LocationDto,
    /// Why Procyon left the file in place.
    pub reason: String,
}

/// A persisted watched folder and its pending work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFolder {
    /// Watched directory.
    pub root: LocationDto,
    /// Grace period before moving files.
    pub delay_hours: u16,
    /// Whether automatic submissions are suspended.
    pub paused: bool,
    /// Ordered rules for new arrivals.
    pub rules: Vec<FilingRule>,
    /// Content classification settings.
    pub classification: FilingClassification,
    /// Immediate directories from the last source scan.
    pub existing_folders: Option<Vec<String>>,
    /// Arrivals that could not be safely classified.
    pub needs_review: Vec<FilingReview>,
    /// Pending and failed assignments.
    pub pending: Vec<FilingStatus>,
    /// Current source or listing error, if any.
    pub error: Option<String>,
}

/// The result of a read-only model scan.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OrganizerPreview {
    /// Destinations and editable descriptions suggested by the model.
    pub destinations: Vec<FilingDestination>,
    /// Immediate directories already present when the preview was scanned.
    pub existing_folders: Vec<String>,
    /// Proposed assignments.
    pub moves: Vec<ApprovedMove>,
    /// Files that received no assignment.
    pub unmatched: Vec<LocationDto>,
    /// Eligible files beyond the current model budget.
    pub unprocessed: Vec<LocationDto>,
}

/// Result of an organizer command. A collect response with no preview is still running.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OrganizerResponse {
    /// The current watched-folder state.
    pub folders: Vec<WatchedFolder>,
    /// Newly started preview.
    pub job_id: Option<Uuid>,
    /// Finished preview.
    pub preview: Option<OrganizerPreview>,
}
