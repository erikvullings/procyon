use super::*;

/// Successful generation publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]

pub struct IngestionReceipt {
    /// Published generation.
    pub generation: u64,
    /// Total chunks.
    pub chunks: usize,
    /// Cache misses embedded.
    pub embedded: usize,
    /// Cached vectors reused.
    pub reused: usize,
}

/// Isolated ingestion failure.
#[derive(Debug, thiserror::Error)]
pub enum IngestionError {
    /// Authoritative catalog failure.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// Pipeline failed and may be retried.
    #[error("semantic ingestion failed: {0}")]
    PipelineFailed(String),
    /// Work is safely paused.
    #[error("semantic ingestion paused: {0}")]
    Paused(String),
    /// Work was cancelled.
    #[error("semantic ingestion cancelled")]
    Cancelled,
    /// Source was intentionally excluded with actionable remediation.
    #[error("semantic ingestion excluded the source: {0}")]
    Excluded(String),
    /// Bounded retry count was exhausted.
    #[error("semantic ingestion retry limit exhausted")]
    RetryExhausted,
    /// The requested durable job does not exist.
    #[error("semantic ingestion job was not found")]
    JobNotFound,
    /// Only failed jobs can be explicitly skipped.
    #[error("semantic ingestion job cannot be skipped from stage {stage}")]
    JobNotSkippable {
        /// Current persisted job stage.
        stage: String,
    },
    /// Authoritative deletion succeeded but derived cleanup needs repair.
    #[error("semantic derived-index cleanup failed: {0}")]
    DerivedCleanup(String),
    /// Backend omitted an expected output.
    #[error("embedding backend omitted an output vector")]
    EmbeddingOutputMissing,
    /// PDF image coverage exceeded its public count representation.
    #[error("PDF image coverage count is invalid")]
    InvalidImageCoverage,
}

pub(crate) struct TokenSignal(pub(crate) CancellationToken);

impl CancellationSignal for TokenSignal {
    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

pub(crate) fn jsonl_invalid_facet_counts(
    converted: &fm_semantic_conversion::ConvertedDocument,
) -> std::collections::BTreeMap<String, u64> {
    let mut counts = std::collections::BTreeMap::new();
    for warning in converted.warnings() {
        if let fm_semantic_conversion::ConversionWarning::InvalidFacetValue { key, count } = warning
        {
            *counts.entry(key.clone()).or_insert(0_u64) += count;
        }
    }
    counts
}

pub(crate) fn jsonl_facet_coverage_notes(
    converted: &fm_semantic_conversion::ConvertedDocument,
) -> Vec<String> {
    let counts = jsonl_invalid_facet_counts(converted);
    if counts.is_empty() {
        return Vec::new();
    }
    let values = counts
        .into_iter()
        .map(|(key, count)| format!("{key}={count}"))
        .collect::<Vec<_>>()
        .join(", ");
    vec![format!("Invalid JSON Lines facet values: {values}.")]
}

/// Plain-language diagnostics for one JSON Lines window, reported to the host
/// as coverage detail so skipped or truncated records are never silent.
pub(crate) fn jsonl_coverage_notes(
    converted: &fm_semantic_conversion::ConvertedDocument,
    window_line: u64,
    empty_window: bool,
) -> Vec<String> {
    use fm_semantic_conversion::ConversionWarning;
    let mut notes = Vec::new();
    let skipped = converted
        .warnings()
        .iter()
        .find_map(|warning| match warning {
            ConversionWarning::SkippedRecords { count } => Some(*count),
            _ => None,
        });
    let first_skipped = converted
        .warnings()
        .iter()
        .filter_map(|warning| match warning {
            ConversionWarning::SkippedRecord { line, .. } => Some(*line),
            _ => None,
        })
        .min();
    if let Some(count) = skipped {
        notes.push(match first_skipped {
            Some(line) => format!(
                "{count} JSON Lines line(s) were skipped as unreadable (first at line {line})."
            ),
            None => format!("{count} JSON Lines line(s) were skipped as unreadable."),
        });
    }
    if empty_window {
        notes.push(format!(
            "The JSON Lines window starting at line {window_line} had no indexable records."
        ));
    }
    if converted.is_partial() {
        notes.push(format!(
            "Records in the JSON Lines window starting at line {window_line} were truncated by conversion limits."
        ));
    }
    notes
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

pub(crate) fn is_media_type(media_type: &str) -> bool {
    matches!(
        media_type,
        "image/jpeg"
            | "image/png"
            | "image/webp"
            | "audio/wav"
            | "audio/mpeg"
            | "audio/flac"
            | "audio/aac"
            | "audio/mp4"
            | "video/mp4"
            | "video/quicktime"
    )
}

pub(crate) fn record_id(document: &IngestionDocument, generation: u64, position: usize) -> String {
    let mut hasher = Sha256::new();
    for part in [
        document.tenant_id.as_str(),
        document.library_id.as_str(),
        document.document_id.as_str(),
        document.occurrence_id.as_str(),
        &generation.to_string(),
        &position.to_string(),
    ] {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }

    sha256_hex(&hasher.finalize())
}

pub(crate) fn structural_role(section_path: &[String], source_position: u32) -> &'static str {
    let headings = section_path
        .iter()
        .map(|value| value.trim().to_ascii_lowercase())
        .collect::<Vec<_>>();
    if headings
        .iter()
        .any(|value| matches!(value.as_str(), "title" | "document title"))
    {
        "title"
    } else if headings.iter().any(|value| {
        matches!(
            value.as_str(),
            "introduction" | "intro" | "overview" | "background"
        )
    }) || source_position == 0
    {
        "introduction"
    } else if headings
        .iter()
        .any(|value| matches!(value.as_str(), "conclusion" | "conclusions" | "closing"))
    {
        "conclusion"
    } else {
        "body"
    }
}
