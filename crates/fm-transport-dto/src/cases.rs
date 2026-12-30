//! Case files: pinned findings and their reproducible export (task 0484).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ConceptAnalysisRequestDto;

/// A named collection of findings in one workspace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseDto {
    /// Case identity.
    pub id: Uuid,
    /// Its name.
    pub name: String,
    /// Creation time, Unix milliseconds.
    pub created_at_ms: i64,
    /// Pinned findings.
    pub items: Vec<CaseItemDto>,
    /// What happened to the case, oldest first; only ever appended to.
    pub log: Vec<CaseLogEntryDto>,
}

/// One entry of a case's activity log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseLogEntryDto {
    /// Unix milliseconds.
    pub at_ms: i64,
    /// `created`, `renamed`, `added`, `removed`, `annotated` or `exported`.
    pub action: String,
    /// What it was done to.
    pub detail: String,
}

/// A pinned passage with its provenance, as it was when pinned.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseItemDto {
    /// Item identity.
    pub id: Uuid,
    /// When it was pinned.
    pub added_at_ms: i64,
    /// Authorized source it came from.
    pub source_id: String,
    /// Passage identity.
    pub chunk_id: String,
    /// File title.
    pub title: String,
    /// Location of the source file.
    pub source_file: String,
    /// SHA-256 of that file when the passage was pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    /// One-based line in the source file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    /// Byte offset of that line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_offset: Option<u64>,
    /// Where the original was published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_url: Option<String>,
    /// Publication date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Publisher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Concept it was found under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept_uri: Option<String>,
    /// Its label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept_label: Option<String>,
    /// Match confidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    /// Model verdict on the passage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stance: Option<String>,
    /// The verdict's reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    /// Model that gave the verdict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verifier_model: Option<String>,
    /// Digest of the verification prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_digest: Option<String>,
    /// Analyst decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    /// The passage text.
    pub excerpt: String,
    /// The analyst's note.
    pub note: String,
    /// The analyst's tags.
    pub tags: Vec<String>,
}

/// A passage to pin, by identity only: everything about it is read from the index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewCaseItemDto {
    /// Authorized source.
    pub source_id: String,
    /// Passage identity.
    pub chunk_id: String,
    /// Vocabulary of the concept.
    #[serde(default)]
    pub vocabulary_id: Option<String>,
    /// Concept it was annotated with.
    #[serde(default)]
    pub concept_uri: Option<String>,
}

/// One change to the cases of a workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CaseChangeDto {
    /// Creates a case.
    Create {
        /// Its name.
        name: String,
    },
    /// Renames a case.
    Rename {
        /// The case.
        #[serde(rename = "caseId")]
        case_id: Uuid,
        /// Its new name.
        name: String,
    },
    /// Pins a passage.
    Add {
        /// The case.
        #[serde(rename = "caseId")]
        case_id: Uuid,
        /// The passage.
        item: Box<NewCaseItemDto>,
    },
    /// Unpins an item.
    Remove {
        /// The case.
        #[serde(rename = "caseId")]
        case_id: Uuid,
        /// The item.
        #[serde(rename = "itemId")]
        item_id: Uuid,
    },
    /// Sets an item's note and tags.
    Annotate {
        /// The case.
        #[serde(rename = "caseId")]
        case_id: Uuid,
        /// The item.
        #[serde(rename = "itemId")]
        item_id: Uuid,
        /// The note.
        note: String,
        /// The tags.
        tags: Vec<String>,
    },
}

/// Lists the cases of a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListCasesRequestDto {
    /// Workspace.
    pub workspace_id: Uuid,
}

/// Changes a case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCaseRequestDto {
    /// Workspace.
    pub workspace_id: Uuid,
    /// What to change.
    pub change: CaseChangeDto,
}

/// The file format of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CaseExportFormatDto {
    /// Comma separated, the manifest as `#` comment lines.
    Csv,
    /// One JSON object per line, the manifest first.
    Jsonl,
    /// A readable report that can be printed to PDF.
    Html,
}

/// Exports a case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportCaseRequestDto {
    /// The case.
    pub case_id: Uuid,
    /// File format.
    pub format: CaseExportFormatDto,
    /// The analysis the findings came from: its scope, vocabulary and filters.
    pub analysis: ConceptAnalysisRequestDto,
}

/// Records carrying one concept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ManifestCountDto {
    /// Concept.
    pub concept_uri: String,
    /// Records.
    pub records: u64,
}

/// A source file and its contents' digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ManifestSourceDto {
    /// Location.
    pub file: String,
    /// SHA-256 of the file, absent when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The file is not what it was when a passage of it was pinned.
    #[serde(default)]
    pub changed_since_pinned: bool,
}

/// What produced an export, so that it can be checked and repeated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseManifestDto {
    /// Procyon version.
    pub procyon_version: String,
    /// Export time, Unix milliseconds.
    pub exported_at_ms: i64,
    /// Digest of the indexed documents in scope.
    pub index_revision: String,
    /// Embedding model identity.
    pub embedding_model: String,
    /// Vocabulary.
    pub vocabulary_id: String,
    /// SHA-256 of the vocabulary's content.
    pub vocabulary_digest: String,
    /// Matching thresholds.
    pub labelling_config: String,
    /// Models that gave the items' verdicts.
    pub verifier_models: Vec<String>,
    /// Prompt digests of those verdicts.
    pub prompt_digests: Vec<String>,
    /// Scope, vocabulary and filters of the analysis.
    pub analysis: ConceptAnalysisRequestDto,
    /// Records carrying any top concept.
    pub matching_records: u64,
    /// Records per top concept.
    pub concepts: Vec<ManifestCountDto>,
    /// Source files of the items.
    pub sources: Vec<ManifestSourceDto>,
}

/// An export, ready to be saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportedCaseDto {
    /// Suggested file name.
    pub file_name: String,
    /// File content.
    pub content: String,
    /// What produced it.
    pub manifest: CaseManifestDto,
}

/// Re-runs the analysis a manifest describes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifyManifestRequestDto {
    /// The manifest of an earlier export.
    pub manifest: CaseManifestDto,
}

/// Something that differs from the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ManifestChangeDto {
    /// What differs.
    pub field: String,
    /// The manifest's value.
    pub before: String,
    /// The value now.
    pub after: String,
}

/// Whether an export can still be reproduced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ManifestCheckDto {
    /// The counts came out the same.
    pub reproduced: bool,
    /// Everything that differs.
    pub changes: Vec<ManifestChangeDto>,
}
