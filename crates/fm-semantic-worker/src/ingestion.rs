//! Resumable worker-side semantic ingestion pipeline.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fm_semantic_conversion::{
    Cancellation, CancellationSignal, Chunker, ConversionBudgets, ConversionContext,
    ConversionOutcome, DocumentConverter, DocumentMetadata, FormatKind, SourceContent,
};
use fm_semantic_docling::converter_with_baseline_fallback;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::embedding::{
    EMBEDDING_PREPROCESSING_VERSION, EmbeddingCacheKey, EmbeddingError, EmbeddingModelIdentity,
    LocalEmbeddingRuntime, case_fold_embedding_input,
};
use crate::semantic_storage::{
    LibraryIndexManifest, Occurrence, SemanticCatalog, StagedGeneration, StagedRecord, StorageError,
};
use crate::{IngestionState, WorkerIngestionBackend, WorkerIngestionInput, WorkerIngestionJob};

const EMBEDDING_CHECKPOINT_INPUTS: usize = 8;

/// Rejects only long PDF text with overwhelming evidence of character-spaced extraction.
/// Short headings and non-Latin writing do not supply enough evidence to exclude a chunk.
pub(crate) fn is_corrupted_pdf_text(text: &str) -> bool {
    let mut words = 0_usize;
    let mut single_letters = 0_usize;
    let mut word_length = 0_usize;
    for character in text.chars().chain(std::iter::once(' ')) {
        if character.is_ascii_alphabetic() {
            word_length += 1;
        } else if word_length > 0 {
            words += 1;
            single_letters += usize::from(word_length == 1);
            word_length = 0;
        }
    }
    words >= 100 && single_letters * 10 >= words * 9
}

pub(crate) fn is_pdf_navigation(
    media_type: &str,
    record_kind: &str,
    section_path: &[String],
    content: &str,
) -> bool {
    media_type == "application/pdf"
        && (record_kind == "navigation"
            || fm_semantic_conversion::is_pdf_toc_section(section_path)
            || fm_semantic_conversion::clean_pdf_toc_text(content).1)
}

/// Persisted ingestion/reconciliation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestionStage {
    /// Candidate was discovered.
    Discovered,
    /// Source bytes are being hashed.
    Hashing,
    /// Source is being converted.
    Converting,
    /// Structural units are being chunked.
    Chunking,
    /// Cache misses are being embedded.
    Embedding,
    /// New generation is durable but not visible.
    Staging,
    /// Derived records are being written.
    Publishing,
    /// Removed records are being reclaimed.
    Deleting,
    /// Work completed successfully.
    Complete,
    /// Work failed after one bounded attempt.
    Failed,
    /// Work is paused for an actionable resource reason.
    Paused,
    /// Work was cancelled.
    Cancelled,
    /// User explicitly skipped the failed candidate.
    Skipped,
}

/// Bounded exponential delay before a persisted retry attempt.
#[must_use]
pub const fn retry_backoff(previous_attempts: u32) -> std::time::Duration {
    std::time::Duration::from_millis(match previous_attempts {
        0 => 0,
        1 => 100,
        2 => 250,
        _ => 1_000,
    })
}

impl IngestionStage {
    /// Returns the stable persisted/event value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Hashing => "hashing",
            Self::Converting => "converting",
            Self::Chunking => "chunking",
            Self::Embedding => "embedding",
            Self::Staging => "staging",
            Self::Publishing => "publishing",
            Self::Deleting => "deleting",
            Self::Complete => "complete",
            Self::Failed => "failed",
            Self::Paused => "paused",
            Self::Cancelled => "cancelled",
            Self::Skipped => "skipped",
        }
    }
}

/// One host-approved, path-free document candidate.
#[derive(Debug, Clone)]
pub struct IngestionDocument {
    /// Stable job identity.
    pub job_id: String,
    /// Tenant boundary.
    pub tenant_id: String,
    /// Enrolled library.
    pub library_id: String,
    /// Logical document identity.
    pub document_id: String,
    /// Source occurrence identity.
    pub occurrence_id: String,
    /// Opaque source locator retained by the host.
    pub source_id: String,
    /// Host-supplied display title for model-owned document prompts.
    pub title: Option<String>,
    /// Enrolled root.
    pub root_id: String,
    /// Optional workspace.
    pub workspace_id: Option<String>,
    /// Trusted media type.
    pub media_type: String,
    /// Host-authorized PDF image consent for a Gemma library.
    pub pdf_images_consented: bool,
    /// Per-document PDF page-image limit; absent means all eligible pages.
    pub pdf_image_page_budget: Option<u32>,
    /// Source modification time in Unix milliseconds.
    pub modified_at_ms: i64,
    /// Bounded source bytes streamed by the host.
    pub bytes: Vec<u8>,
    /// Set when this document is one window of a larger JSON Lines file.
    pub jsonl_window: Option<JsonlWindowSet>,
    /// The source file's size and modification time as the host stamped it, when supplied.
    pub stat_stamp: Option<String>,
    /// Verified, isolated text conversion instead of source bytes.
    #[cfg(feature = "experimental-large-pdf")]
    pub pdf_text: Option<PdfTextSource>,
}

/// Path-free PDF text and digest checked against the anonymous source spool.
#[cfg(feature = "experimental-large-pdf")]
#[derive(Debug, Clone)]
pub struct PdfTextSource {
    /// Streamed source SHA-256.
    pub content_hash: String,
    /// Complete text-only converted document.
    pub converted: fm_semantic_conversion::ConvertedDocument,
    /// Same-source, page-complete image evidence held on anonymous storage.
    pub visual_stage: Option<Arc<std::sync::Mutex<crate::pdf_text_child::StagedPdfVisualPages>>>,
}

/// Position of one document in a JSON Lines window set.
///
/// A JSON Lines file too large to ingest as one document is fed as consecutive
/// windows of whole lines. Each window is an ordinary document with its own
/// occurrence, so it publishes and is replaced atomically on its own, while
/// the set identity lets any window prune windows that a shorter version of
/// the file no longer has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonlWindowSet {
    /// Host occurrence identity shared by every window of the file.
    pub set_id: String,
    /// 0-based window position.
    pub index: u32,
    /// Number of windows in this version of the file.
    pub count: u32,
    /// 1-based source line number of the window's first line.
    pub line: u64,
    /// 0-based source byte offset of the window's first line.
    pub byte_offset: u64,
    /// How the record keys are read, when the root was enrolled with a choice.
    pub mapping: Option<fm_semantic_conversion::JsonlFieldMapping>,
}

impl JsonlWindowSet {
    /// Occurrence identity of window `index` of the set `set_id`.
    #[must_use]
    pub fn occurrence_id(set_id: &str, index: u32) -> String {
        format!("{set_id}{WINDOW_OCCURRENCE_SEPARATOR}{index}")
    }
}

/// Separates a window set identity from the window index in an occurrence id.
pub const WINDOW_OCCURRENCE_SEPARATOR: &str = "#w";

/// Derived occurrence record written before generation publication.
#[derive(Debug, Clone)]
pub struct DerivedRecord {
    /// Stable derived primary key.
    pub record_id: String,
    /// Tenant filter field.
    pub tenant_id: String,
    /// Library filter field.
    pub library_id: String,
    /// Root filter field.
    pub root_id: String,
    /// Optional workspace filter field.
    pub workspace_id: Option<String>,
    /// Media-type filter field.
    pub media_type: String,
    /// Source modification time.
    pub modified_at_ms: i64,
    /// Published generation candidate.
    pub generation: u64,
    /// Normalized vector.
    pub embedding: Vec<f32>,
    /// Complete structurally bounded text indexed for lexical retrieval.
    pub content: String,
    /// Bounded display excerpt.
    pub excerpt: String,
}

/// Derived vector index used only for candidate retrieval.
pub trait DerivedIndex: Send + Sync {
    /// Idempotently stages or replaces records.
    fn upsert(&self, records: &[DerivedRecord]) -> Result<(), String>;
    /// Idempotently removes records.
    fn delete(&self, record_ids: &[String]) -> Result<(), String>;
}

/// Embedding surface consumed by the pipeline.
#[derive(Debug, Clone)]
pub struct DocumentEmbeddingInput {
    /// Structural chunk text, unchanged from the converter.
    pub text: String,
    /// Host-supplied display title, never a filesystem path.
    pub title: Option<String>,
}

/// Embedding and truthful temporal coverage for an opted-in media source.
#[derive(Debug, Clone)]
pub struct MediaEmbedding {
    /// Normalized source vector.
    pub vector: Vec<f32>,
    /// Presentation timestamps of sampled video frames, empty for still images/audio.
    pub sampled_timestamps_ms: Vec<u64>,
}

/// Embedding surface consumed by the pipeline.
pub trait EmbeddingProvider: Send + Sync {
    /// Exact immutable model identity.
    fn identity(&self) -> &EmbeddingModelIdentity;
    /// Maximum PDF page-image scope when this provider actually runs on CPU.
    ///
    /// A host may have enabled images using a target-level accelerator default,
    /// while the worker has discovered that the accelerator is unavailable.
    /// The worker applies this cap independently of host-provided preferences.
    fn cpu_pdf_image_page_budget(&self) -> Option<u32> {
        None
    }
    /// Versioned input transformation used by this model's cache and index.
    fn preprocessing_version(&self) -> &'static str {
        EMBEDDING_PREPROCESSING_VERSION
    }
    /// Returns the exact input representation bound into a cached vector key.
    fn cache_input(&self, input: &str) -> String {
        case_fold_embedding_input(input)
    }
    /// Exact cache input for a document whose title may affect its vector.
    fn cache_document_input(&self, _title: Option<&str>, input: &str) -> String {
        self.cache_input(input)
    }
    /// How many chunks to embed between durable checkpoints.
    ///
    /// A provider that embeds on several lanes at once needs more per call to keep them
    /// busy; each checkpoint is also the unit of resumable work.
    fn batch_hint(&self) -> usize {
        EMBEDDING_CHECKPOINT_INPUTS
    }
    /// Embeds document chunks, allowing models with title-aware prompts.
    fn embed_documents(
        &self,
        inputs: &[DocumentEmbeddingInput],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        self.embed(
            &inputs
                .iter()
                .map(|input| input.text.clone())
                .collect::<Vec<_>>(),
            cancellation,
        )
    }
    /// Embeds a consented media source, without substituting a text converter.
    fn embed_media(
        &self,
        _media_type: &str,
        _bytes: &[u8],
        _cancellation: &CancellationToken,
    ) -> Result<MediaEmbedding, EmbeddingError> {
        Err(EmbeddingError::Backend(
            "active model cannot embed this media type".to_owned(),
        ))
    }
    /// Recovers temporal evidence on a cache hit without rerunning model inference.
    fn media_coverage(
        &self,
        _media_type: &str,
        _bytes: &[u8],
        _cancellation: &CancellationToken,
    ) -> Result<Vec<u64>, EmbeddingError> {
        Err(EmbeddingError::Backend(
            "active model cannot recover media coverage".to_owned(),
        ))
    }
    /// Embeds bounded inputs.
    fn embed(
        &self,
        inputs: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError>;
}

impl EmbeddingProvider for LocalEmbeddingRuntime {
    fn identity(&self) -> &EmbeddingModelIdentity {
        self.identity()
    }

    fn embed(
        &self,
        inputs: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        self.embed(inputs, cancellation)
    }
}

/// Current host resource observations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceState {
    /// Available bytes beneath the semantic data root.
    pub available_disk_bytes: u64,
    /// Whether the device is currently on battery.
    pub on_battery: bool,
    /// Remaining battery percentage, when reported.
    pub battery_percent: Option<u8>,
    /// Whether the host reports serious or critical thermal pressure.
    pub thermal_pressure: bool,
}

/// Injected host resource probe.
pub trait ResourceProbe: Send + Sync {
    /// Reads current resource state.
    fn state(&self) -> ResourceState;
}

/// Sanitized progress event with no excerpts, source bytes, or queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionProgress {
    /// Stable job identity.
    pub job_id: String,
    /// Current stage.
    pub stage: IngestionStage,
    /// Completed work units.
    pub completed: u64,
    /// Total known work units.
    pub total: u64,
    /// Number of isolated failures.
    pub errors: u64,
}

/// Event sink shared by IPC/HTTP/Tauri projections.
pub trait IngestionEventSink: Send + Sync {
    /// Publishes one sanitized progress update.
    fn publish(&self, event: IngestionProgress);
}

/// Query priority controller. Active interactive queries pause new ingestion.
#[derive(Clone, Default)]
pub struct InteractivePriority {
    active_queries: Arc<AtomicUsize>,
}

impl InteractivePriority {
    /// Marks an interactive query active.
    #[must_use]
    pub fn begin_query(&self) -> InteractiveQueryGuard {
        self.active_queries.fetch_add(1, Ordering::AcqRel);
        InteractiveQueryGuard {
            priority: self.clone(),
        }
    }

    fn query_active(&self) -> bool {
        self.active_queries.load(Ordering::Acquire) != 0
    }
}

/// RAII query-priority lease.
pub struct InteractiveQueryGuard {
    priority: InteractivePriority,
}

impl Drop for InteractiveQueryGuard {
    fn drop(&mut self) {
        self.priority.active_queries.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Worker-side conversion, embedding, and atomic publication coordinator.
pub struct IngestionCoordinator {
    catalog: SemanticCatalog,
    converter: Arc<dyn DocumentConverter>,
    conversion_budgets: ConversionBudgets,
    embedder: Arc<dyn EmbeddingProvider>,
    index: Arc<dyn DerivedIndex>,
    resources: Arc<dyn ResourceProbe>,
    events: Arc<dyn IngestionEventSink>,
    priority: InteractivePriority,
    paused: AtomicBool,
    minimum_free_bytes: u64,
    maximum_attempts: u32,
}

/// Queue adapter connecting the versioned IPC feed to the durable pipeline.
pub struct PipelineIngestionBackend {
    coordinator: Arc<IngestionCoordinator>,
    library_manifest: Option<LibraryIndexManifest>,
}

impl PipelineIngestionBackend {
    /// Creates an IPC-facing queue around one configured pipeline.
    #[must_use]
    pub const fn new(coordinator: Arc<IngestionCoordinator>) -> Self {
        Self {
            coordinator,
            library_manifest: None,
        }
    }

    /// Creates a pipeline that registers each host-approved library against
    /// one immutable manifest before accepting its first document.
    #[must_use]
    pub const fn with_library_manifest(
        coordinator: Arc<IngestionCoordinator>,
        library_manifest: LibraryIndexManifest,
    ) -> Self {
        Self {
            coordinator,
            library_manifest: Some(library_manifest),
        }
    }
}

/// Reads the optional JSON Lines window metadata. Either every key is present
/// and consistent, or none is.
fn parse_jsonl_window(
    metadata: &std::collections::BTreeMap<String, String>,
    media_type: &str,
    occurrence_id: &str,
) -> Result<Option<JsonlWindowSet>, String> {
    let Some(set_id) = metadata.get("jsonl_set") else {
        return Ok(None);
    };
    let number = |key: &str| -> Result<u64, String> {
        metadata
            .get(key)
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| format!("ingestion metadata `{key}` is required and numeric"))
    };
    let index = u32::try_from(number("jsonl_window")?)
        .map_err(|_| "ingestion metadata `jsonl_window` is out of range".to_owned())?;
    let count = u32::try_from(number("jsonl_windows")?)
        .map_err(|_| "ingestion metadata `jsonl_windows` is out of range".to_owned())?;
    let line = number("jsonl_line")?;
    let byte_offset = number("jsonl_byte_offset")?;
    if media_type != "application/x-ndjson"
        || set_id.is_empty()
        || count == 0
        || index >= count
        || line == 0
        || occurrence_id != JsonlWindowSet::occurrence_id(set_id, index)
    {
        return Err("ingestion metadata describes an inconsistent JSON Lines window".into());
    }
    let mapping = match metadata.get("jsonl_mapping") {
        None => None,
        Some(raw) => {
            let mapping = serde_json::from_str::<fm_semantic_conversion::JsonlFieldMapping>(raw)
                .map_err(|_| "ingestion metadata `jsonl_mapping` is not a valid mapping")?;
            mapping.validate().map_err(|detail| {
                format!("ingestion metadata `jsonl_mapping` is invalid: {detail}")
            })?;
            Some(mapping)
        }
    };
    Ok(Some(JsonlWindowSet {
        set_id: set_id.clone(),
        index,
        count,
        line,
        byte_offset,
        mapping,
    }))
}

impl WorkerIngestionBackend for PipelineIngestionBackend {
    fn enqueue(
        &self,
        input: WorkerIngestionInput,
        cancellation: CancellationToken,
    ) -> Result<String, String> {
        fn required(
            metadata: &std::collections::BTreeMap<String, String>,
            key: &'static str,
        ) -> Result<String, String> {
            metadata
                .get(key)
                .filter(|value| !value.is_empty())
                .cloned()
                .ok_or_else(|| format!("ingestion metadata `{key}` is required"))
        }

        if let Some(manifest) = &self.library_manifest {
            self.coordinator
                .catalog
                .register_library(&input.tenant_id, &input.library_id, manifest)
                .map_err(|error| error.to_string())?;
        }
        let occurrence_id = required(&input.metadata, "occurrence_id")?;
        let source_id = required(&input.metadata, "source_id")?;
        let root_id = required(&input.metadata, "root_id")?;
        let modified_at_ms = input
            .metadata
            .get("modified_at_ms")
            .map_or(Ok(0), |value| {
                value
                    .parse::<i64>()
                    .map_err(|_| "ingestion metadata `modified_at_ms` is invalid".to_owned())
            })?;
        let requested_pdf_image_page_budget = input
            .metadata
            .get("pdf_image_page_budget")
            .map(|value| {
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|budget| *budget > 0)
                    .ok_or_else(|| {
                        "ingestion metadata `pdf_image_page_budget` is invalid".to_owned()
                    })
            })
            .transpose()?;
        if requested_pdf_image_page_budget.is_some() && !input.pdf_images_consented {
            return Err("PDF image budget requires host-authorized image consent".into());
        }
        let jsonl_window = parse_jsonl_window(&input.metadata, &input.media_type, &occurrence_id)?;
        let document = IngestionDocument {
            job_id: input.job_id.clone(),
            tenant_id: input.tenant_id,
            library_id: input.library_id,
            document_id: input.document_id,
            occurrence_id,
            source_id,
            title: input
                .metadata
                .get("title")
                .filter(|value| !value.is_empty())
                .cloned(),
            root_id,
            workspace_id: input
                .metadata
                .get("workspace_id")
                .filter(|value| !value.is_empty())
                .cloned(),
            media_type: input.media_type,
            pdf_images_consented: input.pdf_images_consented,
            pdf_image_page_budget: requested_pdf_image_page_budget,
            modified_at_ms,
            bytes: input.content,
            jsonl_window,
            stat_stamp: input
                .metadata
                .get(fm_semantic_protocol::STAT_STAMP_METADATA_KEY)
                .filter(|value| !value.is_empty())
                .cloned(),
            #[cfg(feature = "experimental-large-pdf")]
            pdf_text: input.pdf_text,
        };
        if let Some(job) = self
            .coordinator
            .catalog
            .job(&document.job_id)
            .map_err(|_| "semantic ingestion catalog unavailable".to_owned())?
        {
            if job.tenant_id.as_deref() != Some(document.tenant_id.as_str())
                || job.library_id.as_deref() != Some(document.library_id.as_str())
                || job.document_id.as_deref() != Some(document.document_id.as_str())
            {
                return Err("ingestion job identity belongs to a different scope".into());
            }
            if !matches!(job.stage.as_str(), "failed" | "paused" | "cancelled") {
                return Ok(document.job_id);
            }
        }
        self.coordinator
            .catalog
            .register_job(
                &document.job_id,
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
            )
            .map_err(|_| "semantic ingestion catalog unavailable".to_owned())?;
        if input
            .metadata
            .get(fm_semantic_protocol::STAT_PROBE_METADATA_KEY)
            .is_some_and(|value| value == "1")
        {
            // A probe carries no content: it only asks whether the stamp is current. It never
            // converts or publishes anything.
            let unchanged = self
                .coordinator
                .unchanged_by_stat(&document)
                .map_err(|error| error.to_string())?;
            let (stage, detail) = if unchanged {
                (
                    IngestionStage::Complete,
                    fm_semantic_protocol::STAT_UNCHANGED_DETAIL,
                )
            } else {
                (
                    IngestionStage::Skipped,
                    fm_semantic_protocol::STAT_CHANGED_DETAIL,
                )
            };
            self.coordinator
                .transition(&document, stage, 1, Some(detail), 1, 1)
                .map_err(|error| error.to_string())?;
            return Ok(document.job_id);
        }
        let coordinator = Arc::clone(&self.coordinator);
        let job_id = document.job_id.clone();
        std::thread::spawn(move || {
            let _ = coordinator.ingest(&document, &cancellation);
        });
        Ok(job_id)
    }

    fn job(
        &self,
        tenant_id: &str,
        library_id: &str,
        job_id: &str,
    ) -> Result<Option<WorkerIngestionJob>, String> {
        let Some(job) = self
            .coordinator
            .catalog
            .job(job_id)
            .map_err(|_| "semantic ingestion catalog unavailable".to_owned())?
        else {
            return Ok(None);
        };
        if job.tenant_id.as_deref() != Some(tenant_id)
            || job.library_id.as_deref() != Some(library_id)
        {
            return Ok(None);
        }
        let state = match job.stage.as_str() {
            "discovered" | "paused" => IngestionState::Pending,
            "complete" => IngestionState::Completed,
            "failed" => IngestionState::Failed,
            "cancelled" => IngestionState::Cancelled,
            "skipped" => IngestionState::Skipped,
            _ => IngestionState::Running,
        };
        let error = (state == IngestionState::Failed || state == IngestionState::Skipped)
            .then(|| job.detail.clone())
            .flatten();
        let coverage_detail = (state == IngestionState::Completed)
            .then(|| job.detail.clone())
            .flatten();
        Ok(Some(WorkerIngestionJob {
            document_id: job.document_id.unwrap_or_default(),
            state,
            phase: job.stage,
            completed: job.completed,
            total: job.total,
            error,
            coverage_detail,
        }))
    }
}

impl IngestionCoordinator {
    /// Creates a coordinator around deterministic Docling PDF extraction,
    /// baseline fallback, and injected local boundaries.
    #[must_use]
    pub fn new(
        catalog: SemanticCatalog,
        embedder: Arc<dyn EmbeddingProvider>,
        index: Arc<dyn DerivedIndex>,
        resources: Arc<dyn ResourceProbe>,
        events: Arc<dyn IngestionEventSink>,
        priority: InteractivePriority,
    ) -> Self {
        Self::with_converter(
            catalog,
            Arc::new(converter_with_baseline_fallback()),
            embedder,
            index,
            resources,
            events,
            priority,
        )
    }

    /// Creates a coordinator with an explicitly composed converter.
    ///
    /// Hosts use this seam for opt-in capabilities such as OCR without adding
    /// format-specific branches to ingestion.
    #[must_use]
    pub fn with_converter(
        catalog: SemanticCatalog,
        converter: Arc<dyn DocumentConverter>,
        embedder: Arc<dyn EmbeddingProvider>,
        index: Arc<dyn DerivedIndex>,
        resources: Arc<dyn ResourceProbe>,
        events: Arc<dyn IngestionEventSink>,
        priority: InteractivePriority,
    ) -> Self {
        Self {
            catalog,
            converter,
            conversion_budgets: ConversionBudgets::default(),
            embedder,
            index,
            resources,
            events,
            priority,
            paused: AtomicBool::new(false),
            minimum_free_bytes: 512 * 1024 * 1024,
            maximum_attempts: 3,
        }
    }

    /// Replaces per-document conversion limits for explicitly configured
    /// capabilities such as OCR.
    #[must_use]
    pub fn with_conversion_budgets(mut self, budgets: ConversionBudgets) -> Self {
        self.conversion_budgets = budgets;
        self
    }

    /// Pauses new ingestion without affecting query visibility.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Release);
    }

    /// Resumes new ingestion.
    pub fn resume(&self) {
        self.paused.store(false, Ordering::Release);
    }

    /// Marks a failed candidate skipped.
    ///
    /// # Errors
    ///
    /// Returns a durable catalog error.
    pub fn skip(&self, job_id: &str) -> Result<(), IngestionError> {
        let job = self
            .catalog
            .job(job_id)?
            .ok_or(IngestionError::JobNotFound)?;
        if job.stage != IngestionStage::Failed.as_str() {
            return Err(IngestionError::JobNotSkippable { stage: job.stage });
        }
        self.catalog.upsert_job(
            job_id,
            IngestionStage::Skipped.as_str(),
            job.attempts,
            Some("skipped by user"),
        )?;
        self.events.publish(IngestionProgress {
            job_id: job_id.to_owned(),
            stage: IngestionStage::Skipped,
            completed: 0,
            total: 1,
            errors: 0,
        });
        Ok(())
    }

    /// Removes one source occurrence and reclaims its unreferenced derived data.
    ///
    /// Catalog deletion is authoritative: if derived cleanup fails, stale index
    /// candidates are no longer authorized as evidence and can be removed by a
    /// later index repair.
    ///
    /// # Errors
    ///
    /// Returns a durable catalog or derived-index failure.
    pub fn delete_occurrence(
        &self,
        job_id: &str,
        occurrence_id: &str,
    ) -> Result<(), IngestionError> {
        let attempts = self
            .catalog
            .job(job_id)?
            .map_or(1, |job| job.attempts.saturating_add(1));
        self.catalog
            .upsert_job(job_id, IngestionStage::Deleting.as_str(), attempts, None)?;
        self.events.publish(IngestionProgress {
            job_id: job_id.to_owned(),
            stage: IngestionStage::Deleting,
            completed: 0,
            total: 1,
            errors: 0,
        });
        let deleted = self.catalog.delete_occurrence(occurrence_id)?;
        self.index
            .delete(&deleted.record_ids)
            .map_err(IngestionError::DerivedCleanup)?;
        self.catalog
            .upsert_job(job_id, IngestionStage::Complete.as_str(), attempts, None)?;
        self.events.publish(IngestionProgress {
            job_id: job_id.to_owned(),
            stage: IngestionStage::Complete,
            completed: 1,
            total: 1,
            errors: 0,
        });
        Ok(())
    }

    /// Runs or resumes one idempotent ingestion.
    ///
    /// # Errors
    ///
    /// Returns typed cancellation, pause, conversion, embedding, storage, and
    /// derived-index failures. Failures remain isolated to this job.
    pub fn ingest(
        &self,
        document: &IngestionDocument,
        cancellation: &CancellationToken,
    ) -> Result<IngestionReceipt, IngestionError> {
        let pdf_image_page_budget = if document.pdf_images_consented
            && document.media_type == "application/pdf"
            && let Some(cpu_budget) = self.embedder.cpu_pdf_image_page_budget()
        {
            Some(
                document
                    .pdf_image_page_budget
                    .map_or(cpu_budget, |requested| requested.min(cpu_budget)),
            )
        } else {
            document.pdf_image_page_budget
        };
        let previous_attempts = self
            .catalog
            .job(&document.job_id)?
            .map_or(0, |job| job.attempts);
        if previous_attempts >= self.maximum_attempts {
            return Err(IngestionError::RetryExhausted);
        }
        let retry_delay = retry_backoff(previous_attempts);
        let retry_started = std::time::Instant::now();
        while retry_started.elapsed() < retry_delay {
            self.check_cancelled(document, previous_attempts + 1, cancellation)?;
            std::thread::sleep(
                retry_delay
                    .saturating_sub(retry_started.elapsed())
                    .min(std::time::Duration::from_millis(10)),
            );
        }
        let attempts = previous_attempts + 1;
        self.transition(document, IngestionStage::Discovered, attempts, None, 0, 1)?;
        self.check_preconditions(document, attempts, cancellation)?;

        self.transition(document, IngestionStage::Hashing, attempts, None, 0, 1)?;
        #[cfg(feature = "experimental-large-pdf")]
        let content_hash = if let Some(pdf) = &document.pdf_text {
            if !document.bytes.is_empty()
                || document.media_type != "application/pdf"
                || document.pdf_images_consented != pdf.visual_stage.is_some()
                || pdf.converted.format() != FormatKind::Pdf
                || pdf.converted.is_partial()
                || (pdf.converted.units().is_empty() && pdf.visual_stage.is_none())
                || !pdf.converted.visuals().is_empty()
                || !pdf.converted.visual_omissions().is_empty()
                || pdf.content_hash.len() != 64
                || !pdf
                    .content_hash
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
                || pdf.visual_stage.as_ref().is_some_and(|stage| {
                    stage.lock().map_or(true, |stage| {
                        stage.source_digest() != pdf.content_hash || stage.page_count() == 0
                    })
                })
            {
                return Err(self.fail(
                    document,
                    attempts,
                    "isolated PDF text source is incomplete or inconsistent".into(),
                ));
            }
            pdf.content_hash.clone()
        } else {
            sha256_hex(&document.bytes)
        };
        #[cfg(not(feature = "experimental-large-pdf"))]
        let content_hash = sha256_hex(&document.bytes);
        self.check_cancelled(document, attempts, cancellation)?;

        // A document published before with exactly the same source, identity and pipeline needs
        // no conversion, embedding or new generation.
        let signature = self.ingest_signature(document, &content_hash);
        if let Some((generation, chunks)) = self.catalog.generation_with_signature(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            &document.occurrence_id,
            &signature,
        )? {
            // The bytes are unchanged though the stamp may not be (a touched file).
            if let Some(stat) = self.stat_signature(document) {
                self.catalog.record_stat_signature(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                    generation,
                    &stat,
                )?;
            }
            self.transition(
                document,
                IngestionStage::Complete,
                attempts,
                None,
                chunks as u64,
                chunks as u64,
            )?;
            return Ok(IngestionReceipt {
                generation,
                chunks,
                embedded: 0,
                reused: chunks,
            });
        }

        if is_media_type(&document.media_type) {
            return self.ingest_media(document, attempts, content_hash, &signature, cancellation);
        }
        if (document.pdf_images_consented
            && (document.media_type != "application/pdf"
                || self.embedder.identity().model_id != "google-embeddinggemma-2"))
            || (pdf_image_page_budget.is_some()
                && (!document.pdf_images_consented || document.media_type != "application/pdf"))
        {
            return Err(self.fail(
                document,
                attempts,
                "PDF images require an authorized Gemma image-enabled library".into(),
            ));
        }

        self.transition(document, IngestionStage::Converting, attempts, None, 0, 1)?;
        let mut metadata = DocumentMetadata::unknown()
            .with_media_type(&document.media_type)
            .with_byte_length(document.bytes.len() as u64);
        if let Some(window) = &document.jsonl_window {
            metadata = metadata.with_jsonl_origin(window.line, window.byte_offset);
            if let Some(mapping) = &window.mapping {
                metadata = metadata.with_jsonl_mapping(mapping.clone());
            }
        }
        let context = ConversionContext::new()
            .with_budgets(self.conversion_budgets.clone())
            .with_visual_evidence(document.pdf_images_consented)
            .with_cancellation(Cancellation::new(Arc::new(TokenSignal(
                cancellation.clone(),
            ))));
        #[cfg(feature = "experimental-large-pdf")]
        let outcome = if let Some(pdf) = &document.pdf_text {
            ConversionOutcome::Converted(pdf.converted.clone())
        } else {
            self.converter
                .convert(SourceContent::Bytes(&document.bytes), &metadata, &context)
                .map_err(|error| self.fail(document, attempts, error.to_string()))?
        };
        #[cfg(not(feature = "experimental-large-pdf"))]
        let outcome = self
            .converter
            .convert(SourceContent::Bytes(&document.bytes), &metadata, &context)
            .map_err(|error| self.fail(document, attempts, error.to_string()))?;
        let mut empty_jsonl_window = false;
        let converted = match outcome {
            ConversionOutcome::Converted(converted) => converted,
            ConversionOutcome::Cancelled => {
                self.transition(
                    document,
                    IngestionStage::Cancelled,
                    attempts,
                    Some("cancelled"),
                    0,
                    1,
                )?;
                return Err(IngestionError::Cancelled);
            }
            ConversionOutcome::NoTextLayer { detail } => {
                if self.catalog.next_generation(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                )? > 1
                {
                    return Err(self.fail(document, attempts, detail));
                }
                self.transition(
                    document,
                    IngestionStage::Skipped,
                    attempts,
                    Some(&detail),
                    0,
                    1,
                )?;
                return Err(IngestionError::Excluded(detail));
            }
            // A window of a larger JSON Lines file may hold no usable record
            // (blank or unreadable lines only). It still publishes, empty, so
            // that records it held in an earlier version are replaced.
            ConversionOutcome::Skipped { .. } | ConversionOutcome::Malformed { .. }
                if document.jsonl_window.is_some() =>
            {
                empty_jsonl_window = true;
                fm_semantic_conversion::ConvertedDocument::new(
                    self.converter.version(),
                    FormatKind::Jsonl,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )
            }
            ConversionOutcome::Malformed { detail } => {
                return Err(self.fail(document, attempts, detail));
            }
            outcome => {
                let detail = format!("{outcome:?}");
                return Err(self.fail(document, attempts, detail));
            }
        };
        if document.media_type == "application/pdf" && converted.is_partial() {
            return Err(self.fail(
                document,
                attempts,
                "PDF conversion reached its text/output budget; no partial generation published"
                    .into(),
            ));
        }

        self.transition(document, IngestionStage::Chunking, attempts, None, 0, 1)?;
        let chunks = Chunker::default().chunk(&converted);
        let total_chunks = chunks.len();
        let chunks = chunks
            .into_iter()
            .filter(|chunk| {
                chunk.format != FormatKind::Pdf || !is_corrupted_pdf_text(&chunk.embedding_input)
            })
            .collect::<Vec<_>>();
        let excluded_chunks = total_chunks - chunks.len();
        if excluded_chunks > 0 {
            return Err(self.fail(
                document,
                attempts,
                format!(
                    "unreadable PDF text in {excluded_chunks} of {total_chunks} chunks; no partial generation published"
                ),
            ));
        }
        self.check_cancelled(document, attempts, cancellation)?;

        self.transition(
            document,
            IngestionStage::Embedding,
            attempts,
            None,
            0,
            chunks.len() as u64,
        )?;
        let identity = self.embedder.identity();
        let keys = chunks
            .iter()
            .map(|chunk| {
                let normalized = self
                    .embedder
                    .cache_document_input(document.title.as_deref(), &chunk.embedding_input);
                EmbeddingCacheKey::calculate(
                    &normalized,
                    identity,
                    self.embedder.preprocessing_version(),
                    &fm_semantic_conversion::STRUCTURAL_CHUNKER_VERSION.to_string(),
                )
            })
            .collect::<Vec<_>>();
        let mut vectors = vec![None; chunks.len()];
        let mut missing_positions = Vec::new();
        for (position, key) in keys.iter().copied().enumerate() {
            if let Some(vector) = self.catalog.cached_vector(key)? {
                vectors[position] = Some(vector);
            } else {
                missing_positions.push(position);
            }
        }
        let embedded_count = missing_positions.len();
        let mut completed = 0_u64;
        for positions in missing_positions.chunks(self.embedder.batch_hint().max(1)) {
            let inputs = positions
                .iter()
                .map(|position| DocumentEmbeddingInput {
                    text: chunks[*position].embedding_input.clone(),
                    title: document.title.clone(),
                })
                .collect::<Vec<_>>();
            let embedded = self
                .embedder
                .embed_documents(&inputs, cancellation)
                .map_err(|error| self.embedding_error(document, attempts, error))?;
            let checkpoint = positions
                .iter()
                .copied()
                .zip(embedded.iter().cloned())
                .map(|(position, vector)| (keys[position], vector))
                .collect::<Vec<_>>();
            self.catalog
                .cache_vectors(&checkpoint, identity.dimensions)?;
            for (position, vector) in positions.iter().copied().zip(embedded) {
                vectors[position] = Some(vector);
            }
            completed = completed.saturating_add(positions.len() as u64);
            self.transition(
                document,
                IngestionStage::Embedding,
                attempts,
                None,
                completed,
                embedded_count as u64,
            )?;
        }
        self.check_cancelled(document, attempts, cancellation)?;

        let generation = self.catalog.resume_or_next_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
        )?;
        let occurrence = Occurrence {
            occurrence_id: document.occurrence_id.clone(),
            source_id: document.source_id.clone(),
            root_id: document.root_id.clone(),
            workspace_id: document.workspace_id.clone(),
            media_type: document.media_type.clone(),
            modified_at_ms: document.modified_at_ms,
            available: true,
            provenance: "worker-conversion".into(),
        };
        let mut staged_records = Vec::with_capacity(chunks.len() + converted.visuals().len());
        let mut derived_records = Vec::with_capacity(chunks.len() + converted.visuals().len());
        for (position, ((chunk, key), vector)) in chunks.iter().zip(keys).zip(vectors).enumerate() {
            let vector = vector.ok_or(IngestionError::EmbeddingOutputMissing)?;
            let record_id = record_id(document, generation, position);
            let provenance = serde_json::to_string(&chunk.provenance)
                .map_err(|error| self.fail(document, attempts, error.to_string()))?;
            staged_records.push(StagedRecord {
                record_id: record_id.clone(),
                occurrence_id: document.occurrence_id.clone(),
                cache_key: key,
                vector: vector.clone(),
                record_kind: if chunk.is_navigation {
                    "navigation"
                } else {
                    "chunk"
                }
                .into(),
                excerpt: chunk.display_excerpt.clone(),
                content: chunk.embedding_input.clone(),
                token_count: chunk.estimated_tokens,
                section_path: chunk.section_path.clone(),
                structural_role: structural_role(&chunk.section_path, chunk.source_order).into(),
                provenance,
                source_position: chunk.source_order,
                generated: false,
                concept_id: None,
            });
            derived_records.push(DerivedRecord {
                record_id,
                tenant_id: document.tenant_id.clone(),
                library_id: document.library_id.clone(),
                root_id: document.root_id.clone(),
                workspace_id: document.workspace_id.clone(),
                media_type: document.media_type.clone(),
                modified_at_ms: document.modified_at_ms,
                generation,
                embedding: vector,
                content: chunk.embedding_input.clone(),
                excerpt: chunk.display_excerpt.clone(),
            });
        }
        let mut image_embedded = 0;
        let mut image_progress = 0_u64;
        let mut seen = std::collections::HashSet::new();
        let mut image_pages_skipped = std::collections::HashSet::new();
        let mut converted_visuals = converted.visuals().iter();
        #[cfg(feature = "experimental-large-pdf")]
        let mut staged_visuals = document
            .pdf_text
            .as_ref()
            .and_then(|pdf| pdf.visual_stage.as_ref())
            .map(|stage| {
                stage.lock().map_err(|_| {
                    self.fail(document, attempts, "PDF visual stage unavailable".into())
                })
            })
            .transpose()?;
        #[cfg(feature = "experimental-large-pdf")]
        if let Some(stage) = staged_visuals.as_mut() {
            stage
                .rewind()
                .map_err(|error| self.fail(document, attempts, error.to_string()))?;
        }
        #[cfg(feature = "experimental-large-pdf")]
        let mut staged_page_images = std::collections::VecDeque::new();
        let mut next_visual =
            || -> Result<Option<std::borrow::Cow<'_, fm_semantic_conversion::VisualAttachment>>, IngestionError> {
                if let Some(visual) = converted_visuals.next() {
                    return Ok(Some(std::borrow::Cow::Borrowed(visual)));
                }
                #[cfg(feature = "experimental-large-pdf")]
                if let Some(stage) = staged_visuals.as_mut() {
                    if let Some(image) = staged_page_images.pop_front() {
                        return Ok(Some(std::borrow::Cow::Owned(image)));
                    }
                    while let Some(images) = stage
                        .next_page()
                        .map_err(|error| self.fail(document, attempts, error.to_string()))?
                    {
                        staged_page_images.extend(images);
                        if let Some(image) = staged_page_images.pop_front() {
                            return Ok(Some(std::borrow::Cow::Owned(image)));
                        }
                    }
                }
                Ok(None)
            };
        while let Some(visual) = next_visual()? {
            let (page_number, provenance, excerpt, cache_source) = match visual.provenance {
                fm_semantic_conversion::VisualProvenance::PdfImage {
                    page_number,
                    image_index,
                } => (
                    page_number,
                    fm_semantic_conversion::Provenance::PdfImage {
                        page_number,
                        image_index: image_index + 1,
                    },
                    format!("PDF page {page_number}, image {}", image_index + 1),
                    format!("pdf-visual/2:{}", converted.converter()),
                ),
                #[cfg(feature = "experimental-pdf-render")]
                fm_semantic_conversion::VisualProvenance::PdfPageRender { page_number } => (
                    page_number,
                    fm_semantic_conversion::Provenance::PdfPageRender { page_number },
                    format!("PDF page {page_number}, rendered image"),
                    crate::pdf_render_child::RENDER_IDENTITY.to_owned(),
                ),
                _ => continue,
            };
            if pdf_image_page_budget.is_some_and(|page_budget| page_number > page_budget) {
                image_pages_skipped.insert(page_number);
                continue;
            }
            self.check_cancelled(document, attempts, cancellation)?;
            if !seen.insert((page_number, visual.id.clone())) {
                continue;
            }
            let key = EmbeddingCacheKey::calculate(
                &format!("pdf-image/2:{}:{}", visual.media_type.as_str(), visual.id),
                identity,
                self.embedder.preprocessing_version(),
                &cache_source,
            );
            let vector = if let Some(vector) = self.catalog.cached_vector(key)? {
                vector
            } else {
                let media = self
                    .embedder
                    .embed_media(visual.media_type.as_str(), &visual.data, cancellation)
                    .map_err(|error| self.embedding_error(document, attempts, error))?;
                self.catalog
                    .cache_vectors(&[(key, media.vector.clone())], identity.dimensions)?;
                image_embedded += 1;
                media.vector
            };
            let provenance =
                serde_json::to_string(&fm_semantic_conversion::ChunkProvenance::Exact(provenance))
                    .map_err(|error| self.fail(document, attempts, error.to_string()))?;
            let position = staged_records.len();
            let record_id = record_id(document, generation, position);
            staged_records.push(StagedRecord {
                record_id: record_id.clone(),
                occurrence_id: document.occurrence_id.clone(),
                cache_key: key,
                vector: vector.clone(),
                record_kind: "pdf_image".into(),
                excerpt: excerpt.clone(),
                content: String::new(),
                token_count: 0,
                section_path: vec![],
                structural_role: "body".into(),
                provenance,
                source_position: page_number,
                generated: false,
                concept_id: None,
            });
            derived_records.push(DerivedRecord {
                record_id,
                tenant_id: document.tenant_id.clone(),
                library_id: document.library_id.clone(),
                root_id: document.root_id.clone(),
                workspace_id: document.workspace_id.clone(),
                media_type: document.media_type.clone(),
                modified_at_ms: document.modified_at_ms,
                generation,
                embedding: vector,
                content: String::new(),
                excerpt,
            });
            image_progress += 1;
            self.transition(
                document,
                IngestionStage::Embedding,
                attempts,
                None,
                chunks.len() as u64 + image_progress,
                0,
            )?;
        }
        #[cfg(feature = "experimental-large-pdf")]
        if staged_records.is_empty() && document.pdf_text.is_some() {
            return Err(self.fail(
                document,
                attempts,
                "PDF conversion produced no searchable text or images".into(),
            ));
        }
        self.check_cancelled(document, attempts, cancellation)?;
        let mut coverage_details = Vec::new();
        if !converted.visual_omissions().is_empty() {
            let omitted_pages = converted
                .visual_omissions()
                .iter()
                .filter(|omission| {
                    matches!(
                        omission.provenance,
                        Some(fm_semantic_conversion::VisualProvenance::PdfPage { .. })
                    )
                })
                .count();
            let omitted_images = converted.visual_omissions().len() - omitted_pages;
            let examples = converted
                .visual_omissions()
                .iter()
                .take(3)
                .map(|omission| omission.detail.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            coverage_details.push(format!(
                "{} PDF image/page omissions ({omitted_pages} {} with missing visual evidence, {omitted_images} image/XObject {}): {examples}",
                converted.visual_omissions().len(),
                if omitted_pages == 1 { "page" } else { "pages" },
                if omitted_images == 1 { "omission" } else { "omissions" },
            ));
        }
        if let Some(page_budget) = pdf_image_page_budget
            && !image_pages_skipped.is_empty()
        {
            coverage_details.push(format!(
                "PDF images partially indexed (slow device): images on {} page(s) after the first {page_budget} were skipped; PDF text remains indexed.",
                image_pages_skipped.len(),
            ));
        }
        if let Some(window) = &document.jsonl_window {
            coverage_details.extend(jsonl_coverage_notes(
                &converted,
                window.line,
                empty_jsonl_window,
            ));
        }
        let omission_detail = (!coverage_details.is_empty()).then(|| coverage_details.join("; "));

        self.transition(
            document,
            IngestionStage::Staging,
            attempts,
            None,
            0,
            derived_records.len() as u64,
        )?;
        let source_complete = !converted.is_partial()
            && excluded_chunks == 0
            && converted.visual_omissions().is_empty();
        self.catalog.stage_generation(&StagedGeneration {
            tenant_id: document.tenant_id.clone(),
            library_id: document.library_id.clone(),
            document_id: document.document_id.clone(),
            content_hash,
            source_complete,
            pdf_image_skipped_pages: Some(
                u32::try_from(image_pages_skipped.len())
                    .map_err(|_| IngestionError::InvalidImageCoverage)?,
            ),
            generation,
            occurrences: vec![occurrence],
            records: staged_records,
        })?;

        self.transition(
            document,
            IngestionStage::Publishing,
            attempts,
            None,
            0,
            derived_records.len() as u64,
        )?;
        self.index
            .upsert(&derived_records)
            .map_err(|error| self.fail(document, attempts, error))?;
        self.catalog.publish_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
        )?;
        // Only a document that kept all its source text is recognised as unchanged later;
        // the others (partial, with omissions) are ingested again each time, as before.
        if source_complete && omission_detail.is_none() {
            self.catalog.record_ingest_signature(
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
                generation,
                &signature,
            )?;
            if let Some(stat) = self.stat_signature(document) {
                self.catalog.record_stat_signature(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                    generation,
                    &stat,
                )?;
            }
        }
        if let Some(window) = &document.jsonl_window {
            self.prune_stale_jsonl_windows(window)?;
        }
        match self.catalog.reclaim_superseded() {
            Ok(reclaimed) => {
                self.index
                    .delete(&reclaimed.record_ids)
                    .map_err(IngestionError::DerivedCleanup)?;
            }
            Err(StorageError::ReadersActive) => {}
            Err(error) => return Err(error.into()),
        }
        self.transition(
            document,
            IngestionStage::Complete,
            attempts,
            omission_detail.as_deref(),
            derived_records.len() as u64,
            derived_records.len() as u64,
        )?;
        Ok(IngestionReceipt {
            generation,
            chunks: derived_records.len(),
            embedded: embedded_count + image_embedded,
            reused: derived_records
                .len()
                .saturating_sub(embedded_count + image_embedded),
        })
    }

    /// The signature of a document by the host's size-and-time stamp instead of its bytes.
    fn stat_signature(&self, document: &IngestionDocument) -> Option<String> {
        document
            .stat_stamp
            .as_ref()
            .map(|stamp| self.ingest_signature(document, &format!("stat:{stamp}")))
    }

    /// Whether the host may skip reading this document: a complete generation was published
    /// from a file with the same stamp, identity and pipeline.
    ///
    /// # Errors
    ///
    /// Returns a typed catalog failure.
    pub fn unchanged_by_stat(&self, document: &IngestionDocument) -> Result<bool, IngestionError> {
        let Some(signature) = self.stat_signature(document) else {
            return Ok(false);
        };
        Ok(self
            .catalog
            .generation_with_stat_signature(
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
                &document.occurrence_id,
                &signature,
            )?
            .is_some())
    }

    /// Digest of everything that shapes a document's published records: the source bytes, who
    /// and where it is, how it is read, and the pipeline and model that process it.
    fn ingest_signature(&self, document: &IngestionDocument, content_hash: &str) -> String {
        let window = document.jsonl_window.as_ref().map(|window| {
            format!(
                "{}/{}/{}/{}/{}/{}/layout{}",
                window.set_id,
                window.index,
                window.count,
                window.line,
                window.byte_offset,
                serde_json::to_string(&window.mapping).unwrap_or_default(),
                fm_semantic_conversion::JSONL_EMBEDDING_LAYOUT_VERSION
            )
        });
        let identity = self.embedder.identity();
        // Part of the signature of the whole file as well as of its windows: the host asks
        // "unchanged?" about the file (no window) before it feeds any window.
        let jsonl_layout = if document.media_type == "application/x-ndjson" {
            fm_semantic_conversion::JSONL_EMBEDDING_LAYOUT_VERSION.to_string()
        } else {
            String::new()
        };
        let parts = [
            content_hash.to_owned(),
            jsonl_layout,
            document.media_type.clone(),
            document.title.clone().unwrap_or_default(),
            document.source_id.clone(),
            document.root_id.clone(),
            document.workspace_id.clone().unwrap_or_default(),
            document.modified_at_ms.to_string(),
            document.pdf_images_consented.to_string(),
            format!("{:?}", document.pdf_image_page_budget),
            window.unwrap_or_default(),
            format!("{:?}", self.converter.version()),
            fm_semantic_conversion::STRUCTURAL_CHUNKER_VERSION.to_string(),
            identity.model_id.clone(),
            identity.model_revision.clone(),
            self.embedder.preprocessing_version().to_owned(),
        ];
        sha256_hex(parts.join("\u{0}").as_bytes())
    }

    /// Removes windows of a JSON Lines file that a shorter current version no
    /// longer has, so their records stop being evidence immediately.
    fn prune_stale_jsonl_windows(&self, window: &JsonlWindowSet) -> Result<(), IngestionError> {
        let prefix = format!("{}{WINDOW_OCCURRENCE_SEPARATOR}", window.set_id);
        for occurrence_id in self.catalog.occurrence_ids_with_prefix(&prefix)? {
            let stale = occurrence_id[prefix.len()..]
                .parse::<u32>()
                .is_ok_and(|index| index >= window.count);
            if stale {
                let deleted = self.catalog.delete_occurrence(&occurrence_id)?;
                self.index
                    .delete(&deleted.record_ids)
                    .map_err(IngestionError::DerivedCleanup)?;
            }
        }
        Ok(())
    }

    fn ingest_media(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        content_hash: String,
        signature: &str,
        cancellation: &CancellationToken,
    ) -> Result<IngestionReceipt, IngestionError> {
        self.transition(document, IngestionStage::Embedding, attempts, None, 0, 1)?;
        let identity = self.embedder.identity();
        let cache_key = EmbeddingCacheKey::calculate(
            &format!("{}:{content_hash}", document.media_type),
            identity,
            self.embedder.preprocessing_version(),
            "original-media/1",
        );
        let cached = self.catalog.cached_vector(cache_key)?;
        let (embedding, embedded) = if let Some(vector) = cached {
            let sampled_timestamps_ms = self
                .embedder
                .media_coverage(&document.media_type, &document.bytes, cancellation)
                .map_err(|error| self.embedding_error(document, attempts, error))?;
            (
                MediaEmbedding {
                    vector,
                    sampled_timestamps_ms,
                },
                0,
            )
        } else {
            let media = self
                .embedder
                .embed_media(&document.media_type, &document.bytes, cancellation)
                .map_err(|error| self.embedding_error(document, attempts, error))?;
            self.catalog
                .cache_vectors(&[(cache_key, media.vector.clone())], identity.dimensions)?;
            (media, 1)
        };
        self.check_cancelled(document, attempts, cancellation)?;
        let generation = self.catalog.resume_or_next_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
        )?;
        let kind = document.media_type.split('/').next().unwrap_or("media");
        let title = document
            .title
            .as_deref()
            .unwrap_or(kind)
            .chars()
            .take(256)
            .collect::<String>();
        let excerpt = if embedding.sampled_timestamps_ms.is_empty() {
            format!("{kind}: {title} (file-level evidence)")
        } else {
            format!(
                "{kind}: {title} ({} sampled frames; partial temporal coverage)",
                embedding.sampled_timestamps_ms.len()
            )
        };
        let provenance = serde_json::to_string(&fm_semantic_conversion::ChunkProvenance::Exact(
            fm_semantic_conversion::Provenance::Media {
                sampled_timestamps_ms: embedding.sampled_timestamps_ms,
            },
        ))
        .map_err(|error| self.fail(document, attempts, error.to_string()))?;
        let record_id = record_id(document, generation, 0);
        let occurrence = Occurrence {
            occurrence_id: document.occurrence_id.clone(),
            source_id: document.source_id.clone(),
            root_id: document.root_id.clone(),
            workspace_id: document.workspace_id.clone(),
            media_type: document.media_type.clone(),
            modified_at_ms: document.modified_at_ms,
            available: true,
            provenance: "worker-media".into(),
        };
        self.transition(document, IngestionStage::Staging, attempts, None, 0, 1)?;
        self.catalog.stage_generation(&StagedGeneration {
            tenant_id: document.tenant_id.clone(),
            library_id: document.library_id.clone(),
            document_id: document.document_id.clone(),
            content_hash,
            source_complete: false,
            pdf_image_skipped_pages: None,
            generation,
            occurrences: vec![occurrence],
            records: vec![StagedRecord {
                record_id: record_id.clone(),
                occurrence_id: document.occurrence_id.clone(),
                cache_key,
                vector: embedding.vector.clone(),
                record_kind: kind.into(),
                excerpt: excerpt.clone(),
                content: title.clone(),
                token_count: 0,
                section_path: vec![],
                structural_role: "media".into(),
                provenance,
                source_position: 0,
                generated: false,
                concept_id: None,
            }],
        })?;
        self.transition(document, IngestionStage::Publishing, attempts, None, 0, 1)?;
        self.index
            .upsert(&[DerivedRecord {
                record_id,
                tenant_id: document.tenant_id.clone(),
                library_id: document.library_id.clone(),
                root_id: document.root_id.clone(),
                workspace_id: document.workspace_id.clone(),
                media_type: document.media_type.clone(),
                modified_at_ms: document.modified_at_ms,
                generation,
                embedding: embedding.vector,
                content: title,
                excerpt,
            }])
            .map_err(|error| self.fail(document, attempts, error))?;
        self.catalog.publish_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
        )?;
        self.catalog.record_ingest_signature(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
            signature,
        )?;
        if let Some(stat) = self.stat_signature(document) {
            self.catalog.record_stat_signature(
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
                generation,
                &stat,
            )?;
        }
        match self.catalog.reclaim_superseded() {
            Ok(reclaimed) => self
                .index
                .delete(&reclaimed.record_ids)
                .map_err(IngestionError::DerivedCleanup)?,
            Err(StorageError::ReadersActive) => {}
            Err(error) => return Err(error.into()),
        }
        self.transition(document, IngestionStage::Complete, attempts, None, 1, 1)?;
        Ok(IngestionReceipt {
            generation,
            chunks: 1,
            embedded,
            reused: 1 - embedded,
        })
    }

    fn check_preconditions(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        cancellation: &CancellationToken,
    ) -> Result<(), IngestionError> {
        self.check_cancelled(document, attempts, cancellation)?;
        let reason = if self.paused.load(Ordering::Acquire) {
            Some("paused by user")
        } else if self.priority.query_active() {
            Some("interactive query has priority")
        } else {
            let resources = self.resources.state();
            if resources.available_disk_bytes < self.minimum_free_bytes {
                Some("insufficient free disk space")
            } else if resources.thermal_pressure {
                Some("thermal pressure")
            } else if resources.on_battery
                && resources
                    .battery_percent
                    .is_some_and(|percent| percent < 15)
            {
                Some("low battery")
            } else {
                None
            }
        };
        if let Some(reason) = reason {
            self.transition(
                document,
                IngestionStage::Paused,
                attempts,
                Some(reason),
                0,
                1,
            )?;
            return Err(IngestionError::Paused(reason.to_owned()));
        }
        Ok(())
    }

    fn check_cancelled(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        cancellation: &CancellationToken,
    ) -> Result<(), IngestionError> {
        if cancellation.is_cancelled() {
            self.transition(
                document,
                IngestionStage::Cancelled,
                attempts,
                Some("cancelled"),
                0,
                1,
            )?;
            return Err(IngestionError::Cancelled);
        }
        Ok(())
    }

    fn embedding_error(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        error: EmbeddingError,
    ) -> IngestionError {
        if matches!(error, EmbeddingError::Cancelled) {
            match self.transition(
                document,
                IngestionStage::Cancelled,
                attempts,
                Some("cancelled"),
                0,
                1,
            ) {
                Ok(()) => IngestionError::Cancelled,
                Err(storage) => storage,
            }
        } else {
            self.fail(document, attempts, error.to_string())
        }
    }

    fn fail(&self, document: &IngestionDocument, attempts: u32, detail: String) -> IngestionError {
        let sanitized = if detail.chars().count() > 256 {
            format!("{}...", detail.chars().take(253).collect::<String>())
        } else {
            detail
        };
        match self.transition(
            document,
            IngestionStage::Failed,
            attempts,
            Some(&sanitized),
            0,
            1,
        ) {
            Ok(()) => IngestionError::PipelineFailed(sanitized),
            Err(error) => error,
        }
    }

    fn transition(
        &self,
        document: &IngestionDocument,
        stage: IngestionStage,
        attempts: u32,
        detail: Option<&str>,
        completed: u64,
        total: u64,
    ) -> Result<(), IngestionError> {
        let (completed, total) =
            if matches!(stage, IngestionStage::Paused | IngestionStage::Cancelled)
                && completed == 0
                && total == 1
            {
                match self.catalog.job(&document.job_id)? {
                    Some(job)
                        if job.stage == IngestionStage::Embedding.as_str() && job.total == 0 =>
                    {
                        (job.completed, job.total)
                    }
                    _ => (completed, total),
                }
            } else {
                (completed, total)
            };
        self.catalog.upsert_job_progress(
            &document.job_id,
            stage.as_str(),
            if matches!(stage, IngestionStage::Paused | IngestionStage::Cancelled) {
                attempts.saturating_sub(1)
            } else {
                attempts
            },
            detail,
            completed,
            total,
        )?;
        self.events.publish(IngestionProgress {
            job_id: document.job_id.clone(),
            stage,
            completed,
            total,
            errors: u64::from(stage == IngestionStage::Failed),
        });
        Ok(())
    }
}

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

struct TokenSignal(CancellationToken);

impl CancellationSignal for TokenSignal {
    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

/// Plain-language diagnostics for one JSON Lines window, reported to the host
/// as coverage detail so skipped or truncated records are never silent.
fn jsonl_coverage_notes(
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

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

fn is_media_type(media_type: &str) -> bool {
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

fn record_id(document: &IngestionDocument, generation: u64, position: usize) -> String {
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

fn structural_role(section_path: &[String], source_position: u32) -> &'static str {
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use tempfile::tempdir;

    use super::*;
    use crate::embedding::VectorNormalization;
    use crate::semantic_storage::{
        DistanceMetric, LibraryIndexManifest, QueryFilters, VectorIndexKind, choose_index_kind,
    };
    use lopdf::{Document, Object, Stream, dictionary};

    struct FakeEmbedder {
        identity: EmbeddingModelIdentity,
        cpu_pdf_image_page_budget: Mutex<Option<u32>>,
        calls: Mutex<usize>,
        media_calls: Mutex<usize>,
        fail_media: AtomicBool,
        cancel_after_first_media: AtomicBool,
        remaining_before_failure: Mutex<Option<usize>>,
    }

    impl EmbeddingProvider for FakeEmbedder {
        fn identity(&self) -> &EmbeddingModelIdentity {
            &self.identity
        }

        fn cpu_pdf_image_page_budget(&self) -> Option<u32> {
            *self
                .cpu_pdf_image_page_budget
                .lock()
                .expect("CPU page budget")
        }

        fn embed(
            &self,
            inputs: &[String],
            cancellation: &CancellationToken,
        ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
            if cancellation.is_cancelled() {
                return Err(EmbeddingError::Cancelled);
            }
            let mut remaining = self.remaining_before_failure.lock().expect("failure lock");
            if let Some(allowed) = remaining.as_mut() {
                if *allowed < inputs.len() {
                    return Err(EmbeddingError::Backend("injected failure".into()));
                }
                *allowed -= inputs.len();
            }
            *self.calls.lock().expect("calls") += inputs.len();
            Ok(inputs.iter().map(|_| vec![1.0, 0.0, 0.0]).collect())
        }

        fn embed_media(
            &self,
            media_type: &str,
            _bytes: &[u8],
            cancellation: &CancellationToken,
        ) -> Result<MediaEmbedding, EmbeddingError> {
            assert!(matches!(media_type, "image/jpeg" | "image/png"));
            let mut calls = self.media_calls.lock().expect("media calls");
            *calls += 1;
            if *calls == 1 && self.cancel_after_first_media.load(Ordering::Acquire) {
                cancellation.cancel();
            }
            if self.fail_media.load(Ordering::Acquire) {
                return Err(EmbeddingError::Backend("injected image failure".into()));
            }
            Ok(MediaEmbedding {
                vector: vec![0.0, 1.0, 0.0],
                sampled_timestamps_ms: vec![],
            })
        }
    }

    #[derive(Default)]
    struct FakeIndex {
        records: Mutex<BTreeMap<String, DerivedRecord>>,
        fail_next: AtomicBool,
    }

    impl DerivedIndex for FakeIndex {
        fn upsert(&self, records: &[DerivedRecord]) -> Result<(), String> {
            if self.fail_next.swap(false, Ordering::AcqRel) {
                return Err("injected index failure".into());
            }
            self.records.lock().expect("records").extend(
                records
                    .iter()
                    .cloned()
                    .map(|record| (record.record_id.clone(), record)),
            );
            Ok(())
        }

        fn delete(&self, record_ids: &[String]) -> Result<(), String> {
            let mut records = self.records.lock().expect("records");
            for record_id in record_ids {
                records.remove(record_id);
            }
            Ok(())
        }
    }

    struct FixedResources(ResourceState);

    impl ResourceProbe for FixedResources {
        fn state(&self) -> ResourceState {
            self.0
        }
    }

    #[derive(Default)]
    struct Events(Mutex<Vec<IngestionProgress>>);

    impl IngestionEventSink for Events {
        fn publish(&self, event: IngestionProgress) {
            self.0.lock().expect("events").push(event);
        }
    }

    struct Fixture {
        _directory: tempfile::TempDir,
        catalog: SemanticCatalog,
        coordinator: Arc<IngestionCoordinator>,
        embedder: Arc<FakeEmbedder>,
        index: Arc<FakeIndex>,
    }

    impl Fixture {
        fn new(resources: ResourceState) -> Self {
            Self::with_model(resources, "model-a")
        }

        fn with_model(resources: ResourceState, model_id: &str) -> Self {
            let directory = tempdir().expect("temp directory");
            let catalog =
                SemanticCatalog::open(directory.path().join("catalog.sqlite")).expect("catalog");
            catalog
                .register_library(
                    "tenant-a",
                    "library-a",
                    &LibraryIndexManifest {
                        zvec_schema_version: 1,
                        dimensions: 3,
                        distance_metric: DistanceMetric::Cosine,
                        model_revision: "revision-a".into(),
                        tokenizer: "tokenizer-a".into(),
                        embedding_preprocessing: "unicode-default-case-fold/1".into(),
                        converter_version: "baseline/1".into(),
                        chunker_version: "structural/2".into(),
                        normalization: VectorNormalization::L2,
                    },
                )
                .expect("library");
            let embedder = Arc::new(FakeEmbedder {
                identity: EmbeddingModelIdentity {
                    model_id: model_id.into(),
                    model_revision: "revision-a".into(),
                    tokenizer: "tokenizer-a".into(),
                    dimensions: 3,
                    max_input_tokens: 512,
                },
                cpu_pdf_image_page_budget: Mutex::new(None),
                calls: Mutex::new(0),
                media_calls: Mutex::new(0),
                fail_media: AtomicBool::new(false),
                cancel_after_first_media: AtomicBool::new(false),
                remaining_before_failure: Mutex::new(None),
            });
            let index = Arc::new(FakeIndex::default());
            let coordinator = Arc::new(IngestionCoordinator::new(
                catalog.clone(),
                embedder.clone(),
                index.clone(),
                Arc::new(FixedResources(resources)),
                Arc::new(Events::default()),
                InteractivePriority::default(),
            ));
            Self {
                _directory: directory,
                catalog,
                coordinator,
                embedder,
                index,
            }
        }

        fn document(&self, body: &str) -> IngestionDocument {
            IngestionDocument {
                job_id: "job-a".into(),
                tenant_id: "tenant-a".into(),
                library_id: "library-a".into(),
                document_id: "document-a".into(),
                occurrence_id: "occurrence-a".into(),
                source_id: "source-a".into(),
                title: None,
                root_id: "root-a".into(),
                workspace_id: Some("workspace-a".into()),
                media_type: "text/plain".into(),
                pdf_images_consented: false,
                pdf_image_page_budget: None,
                modified_at_ms: 1_000,
                bytes: body.as_bytes().to_vec(),
                jsonl_window: None,
                stat_stamp: None,
                #[cfg(feature = "experimental-large-pdf")]
                pdf_text: None,
            }
        }

        fn visible_excerpt(&self) -> String {
            let records = self.index.records.lock().expect("records");
            let candidates = records.keys().cloned().collect::<Vec<_>>();
            let evidence = self
                .catalog
                .begin_read()
                .expect("reader")
                .filter_visible_candidates(
                    &candidates,
                    &QueryFilters {
                        tenant_id: "tenant-a".into(),
                        ..QueryFilters::default()
                    },
                )
                .expect("evidence");
            let record = records.get(&evidence[0].record_id).expect("visible record");
            record.excerpt.clone()
        }
    }

    fn healthy_resources() -> ResourceState {
        ResourceState {
            available_disk_bytes: u64::MAX,
            on_battery: false,
            battery_percent: None,
            thermal_pressure: false,
        }
    }

    struct MediaEmbedder {
        identity: EmbeddingModelIdentity,
        embed_calls: Arc<std::sync::atomic::AtomicUsize>,
        cancel_during_embed: bool,
    }

    impl EmbeddingProvider for MediaEmbedder {
        fn identity(&self) -> &EmbeddingModelIdentity {
            &self.identity
        }

        fn embed(
            &self,
            _inputs: &[String],
            _cancellation: &CancellationToken,
        ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
            panic!("media must not be processed as text");
        }

        fn embed_media(
            &self,
            media_type: &str,
            _bytes: &[u8],
            _cancellation: &CancellationToken,
        ) -> Result<MediaEmbedding, EmbeddingError> {
            assert_eq!(media_type, "video/mp4");
            self.embed_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.cancel_during_embed {
                return Err(EmbeddingError::Cancelled);
            }
            Ok(MediaEmbedding {
                vector: vec![0.0, 1.0, 0.0],
                sampled_timestamps_ms: vec![0, 1_000],
            })
        }

        fn media_coverage(
            &self,
            media_type: &str,
            _bytes: &[u8],
            _cancellation: &CancellationToken,
        ) -> Result<Vec<u64>, EmbeddingError> {
            assert_eq!(media_type, "video/mp4");
            Ok(vec![0, 1_000])
        }
    }

    #[test]
    fn media_ingestion_publishes_a_vector_with_honest_sampled_video_evidence() {
        let mut fixture = Fixture::new(healthy_resources());
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        fixture.coordinator = Arc::new(IngestionCoordinator::new(
            fixture.catalog.clone(),
            Arc::new(MediaEmbedder {
                identity: fixture.embedder.identity.clone(),
                embed_calls: Arc::clone(&calls),
                cancel_during_embed: false,
            }),
            fixture.index.clone(),
            Arc::new(FixedResources(healthy_resources())),
            Arc::new(Events::default()),
            InteractivePriority::default(),
        ));
        let mut document = fixture.document("video bytes");
        document.media_type = "video/mp4".to_owned();
        document.title = Some("Vacation clip".to_owned());
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .unwrap();

        assert_eq!(receipt.chunks, 1);
        assert_eq!(receipt.embedded, 1);
        let records = fixture.index.records.lock().unwrap();
        let record = records.values().next().unwrap();
        assert_eq!(record.embedding, vec![0.0, 1.0, 0.0]);
        let evidence = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                std::slice::from_ref(&record.record_id),
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        assert!(evidence[0].provenance.contains("sampledTimestampsMs"));
        assert!(evidence[0].provenance.contains("1000"));
        drop(records);

        document.job_id = "job-b".to_owned();
        let repeated = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .unwrap();
        assert_eq!(repeated.reused, 1);
        assert_eq!(
            repeated.generation, receipt.generation,
            "an unchanged photo or clip is not published again"
        );
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn media_inference_cancellation_persists_cancelled_job() {
        let mut fixture = Fixture::new(healthy_resources());
        fixture.coordinator = Arc::new(IngestionCoordinator::new(
            fixture.catalog.clone(),
            Arc::new(MediaEmbedder {
                identity: fixture.embedder.identity.clone(),
                embed_calls: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                cancel_during_embed: true,
            }),
            fixture.index.clone(),
            Arc::new(FixedResources(healthy_resources())),
            Arc::new(Events::default()),
            InteractivePriority::default(),
        ));
        let mut document = fixture.document("video bytes");
        document.media_type = "video/mp4".into();

        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::Cancelled)
        ));
        assert_eq!(
            fixture.catalog.job("job-a").unwrap().unwrap().stage,
            "cancelled"
        );
        assert!(fixture.index.records.lock().unwrap().is_empty());
    }

    fn positioned_pdf(content: &str) -> Vec<u8> {
        positioned_pdf_pages(&[content])
    }

    fn positioned_pdf_pages(contents: &[&str]) -> Vec<u8> {
        let mut document = Document::with_version("1.5");
        let pages_id = document.new_object_id();
        let font_id = document.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = document.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let page_ids = contents
            .iter()
            .map(|content| {
                let content_id =
                    document.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
                document.add_object(dictionary! {
                    "Type" => "Page",
                    "Parent" => pages_id,
                    "Contents" => content_id,
                    "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                })
            })
            .collect::<Vec<_>>();
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => page_ids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
                "Count" => contents.len() as i64,
                "Resources" => resources_id,
            }),
        );
        let catalog_id = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog_id);
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).expect("save positioned PDF");
        bytes
    }

    #[test]
    fn preferred_pdf_converter_respects_explicit_partial_page_windows() {
        let fixture = Fixture::new(healthy_resources());
        let bytes = positioned_pdf_pages(&[
            "BT /F1 12 Tf 72 720 Td (First page source.) Tj ET",
            "BT /F1 12 Tf 72 720 Td (Second page source.) Tj ET",
        ]);
        let context = ConversionContext::new()
            .with_pdf_page_window(fm_semantic_conversion::PdfPageWindow::new(2, 2).unwrap());
        let outcome = fixture
            .coordinator
            .converter
            .convert(
                SourceContent::Bytes(&bytes),
                &DocumentMetadata::unknown().with_media_type("application/pdf"),
                &context,
            )
            .expect("convert window");
        let converted = outcome.document().expect("partial PDF");
        assert!(converted.is_partial(), "a page window cannot be published");
        assert!(converted.units().iter().all(|unit| matches!(
            unit.provenance,
            fm_semantic_conversion::Provenance::PdfBlock { page_number: 2, .. }
        )));
        assert!(!converted.units().is_empty());
    }

    fn pdf_with_images() -> Vec<u8> {
        // Distinct figures: identical pictures are stored once, so each page needs its own.
        pdf_with_figures(true)
    }

    fn pdf_with_figures(distinct: bool) -> Vec<u8> {
        let bytes = positioned_pdf_pages(&[
            "BT /F1 12 Tf 72 720 Td (First page has text and a figure.) Tj ET",
            "BT /F1 12 Tf 72 720 Td (Second page has a figure too.) Tj ET",
            "",
        ]);
        let mut pdf = Document::load_mem(&bytes).expect("fixture");
        let pages = pdf.get_pages();
        let inherited_resources = pdf
            .get_object(pages[&1])
            .expect("page")
            .as_dict()
            .expect("page dictionary")
            .get(b"Parent")
            .expect("parent")
            .as_reference()
            .expect("parent reference");
        let font = pdf
            .get_object(inherited_resources)
            .expect("pages")
            .as_dict()
            .expect("pages dictionary")
            .get(b"Resources")
            .expect("resources")
            .as_reference()
            .expect("resources reference");
        for page in pages.values() {
            let resources = pdf.get_object(font).expect("resources").clone();
            let resources_id = pdf.add_object(resources);
            pdf.get_object_mut(*page)
                .expect("page")
                .as_dict_mut()
                .expect("page dictionary")
                .set("Resources", resources_id);
        }
        let jpeg = vec![
            0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 2, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0,
            0xff, 0xd9,
        ];
        for page in [1, 2] {
            let mut bytes = jpeg.clone();
            if distinct && page == 2 {
                bytes.splice(
                    bytes.len() - 2..bytes.len() - 2,
                    [0xff, 0xfe, 0, 4, b'A', b'B'],
                );
            }
            let image = pdf.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Image", "Width" => 2,
                    "Height" => 1, "ColorSpace" => "DeviceRGB",
                    "BitsPerComponent" => 8, "Filter" => "DCTDecode",
                },
                bytes,
            ));
            pdf.add_xobject(pages[&page], b"Figure", image)
                .expect("figure");
            let content_id = pdf.get_page_contents(pages[&page])[0];
            let content = pdf
                .get_object_mut(content_id)
                .expect("page content")
                .as_stream_mut()
                .expect("content stream");
            let mut drawing = content.get_plain_content().expect("page content bytes");
            drawing.extend_from_slice(b"q /Figure Do Q\n");
            content.set_plain_content(drawing);
        }
        let unsupported = pdf.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 2,
                "Height" => 1, "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8, "Filter" => "FlateDecode",
            },
            vec![0; 6],
        ));
        pdf.add_xobject(pages[&3], b"Scan", unsupported)
            .expect("scan");
        let content_id = pdf.get_page_contents(pages[&3])[0];
        let content = pdf
            .get_object_mut(content_id)
            .expect("page content")
            .as_stream_mut()
            .expect("content stream");
        let mut drawing = content.get_plain_content().expect("page content bytes");
        drawing.extend_from_slice(b"q /Scan Do Q\n");
        content.set_plain_content(drawing);
        let mut result = Vec::new();
        pdf.save_to(&mut result).expect("save mixed PDF");
        result
    }

    fn pdf_over_former_image_cap() -> Vec<u8> {
        let pages = vec!["q /Figure Do Q\nBT /F1 12 Tf 72 720 Td (Page text) Tj ET"; 33];
        let bytes = positioned_pdf_pages(&pages);
        let mut pdf = Document::load_mem(&bytes).expect("load PDF");
        let image = pdf.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 2,
                "Height" => 1, "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8, "Filter" => "DCTDecode",
            },
            vec![
                0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 2, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11,
                0, 0xff, 0xd9,
            ],
        ));
        let resources_id = pdf.get_page_resources(pdf.get_pages()[&1]).unwrap().1[0];
        pdf.get_dictionary_mut(resources_id)
            .expect("inherited resources")
            .set("XObject", dictionary! { "Figure" => image });
        let mut result = Vec::new();
        pdf.save_to(&mut result).expect("save oversized image PDF");
        result
    }

    #[test]
    fn consented_gemma_pdf_images_publish_with_text_and_disclose_unsupported_pages() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = pdf_with_images();
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("text only");
        assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 0);
        document.job_id = "job-images".into();
        document.pdf_images_consented = true;
        fixture
            .catalog
            .register_job(
                &document.job_id,
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
            )
            .expect("register scoped job");
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("images");
        assert_eq!(receipt.chunks, 4, "text and PDF image records");
        assert_eq!(
            *fixture.embedder.media_calls.lock().unwrap(),
            2,
            "each distinct image is embedded once"
        );
        let records = fixture.index.records.lock().unwrap();
        let evidence = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                &records.keys().cloned().collect::<Vec<_>>(),
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        let images = evidence
            .iter()
            .filter(|entry| entry.record_kind == "pdf_image")
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 2);
        assert!(
            images
                .iter()
                .any(|entry| entry.provenance.contains("\"page_number\":1")
                    && entry.provenance.contains("\"image_index\":1"))
        );
        assert!(
            images
                .iter()
                .any(|entry| entry.provenance.contains("\"page_number\":2")
                    && entry.provenance.contains("\"image_index\":1"))
        );
        assert!(
            images
                .iter()
                .all(|entry| entry.provenance.contains("pdfImage"))
        );
        let detail = fixture
            .catalog
            .job("job-images")
            .unwrap()
            .unwrap()
            .detail
            .unwrap();
        assert!(detail.contains("1 page with missing visual evidence"));
        assert!(detail.contains("1 image/XObject omission"));
        assert!(detail.contains("page 3"));
        let status = PipelineIngestionBackend::new(fixture.coordinator.clone())
            .job("tenant-a", "library-a", "job-images")
            .unwrap()
            .unwrap();
        assert_eq!(status.state, IngestionState::Completed);
        assert_eq!(status.coverage_detail.as_deref(), Some(detail.as_str()));
        assert!(status.error.is_none());
    }

    #[test]
    fn failed_pdf_image_embedding_preserves_the_previous_complete_generation() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = pdf_with_images();
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("baseline");
        document.job_id = "job-images".into();
        document.pdf_images_consented = true;
        fixture.embedder.fail_media.store(true, Ordering::Release);
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        assert!(fixture.visible_excerpt().contains("First page"));
        assert!(fixture.catalog.job("job-images").unwrap().unwrap().stage == "failed");
    }

    #[test]
    fn interrupted_pdf_image_embedding_reuses_first_page_without_partial_publication() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = pdf_with_figures(true);
        let baseline = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("initial image-off PDF");
        document.pdf_images_consented = true;
        document.job_id = "job-page-retry".into();
        fixture
            .embedder
            .cancel_after_first_media
            .store(true, Ordering::Release);
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::Cancelled)
        ));
        assert!(fixture.visible_excerpt().contains("First page"));
        assert_eq!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
        let interrupted = fixture.catalog.job(&document.job_id).unwrap().unwrap();
        assert_eq!(
            interrupted.completed,
            baseline.chunks as u64 + 1,
            "first image checkpointed"
        );
        assert_eq!(interrupted.total, 0, "visual total remains unknown");
        fixture
            .embedder
            .cancel_after_first_media
            .store(false, Ordering::Release);
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("resume two-page PDF");
        assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 2);
        let candidates = fixture
            .index
            .records
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let evidence = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                &candidates,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        assert_eq!(
            evidence
                .iter()
                .filter(|record| record.record_kind == "pdf_image")
                .count(),
            2
        );
        assert!(evidence.iter().all(|record| record.generation == 2));
    }

    #[test]
    fn queued_job_reports_persisted_image_progress_to_its_scope() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        fixture
            .catalog
            .register_job("job-image-progress", "tenant-a", "library-a", "document-a")
            .unwrap();
        fixture
            .catalog
            .upsert_job_progress("job-image-progress", "embedding", 1, None, 2, 0)
            .unwrap();
        let backend = PipelineIngestionBackend::new(fixture.coordinator.clone());
        let job = backend
            .job("tenant-a", "library-a", "job-image-progress")
            .unwrap()
            .unwrap();
        assert_eq!(job.state, IngestionState::Running);
        assert_eq!((job.completed, job.total), (2, 0));
        assert!(
            backend
                .job("tenant-b", "library-a", "job-image-progress")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn failed_mixed_pdf_publication_keeps_old_generation_until_retry() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = pdf_with_images();
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("previous text generation");
        document.pdf_images_consented = true;
        document.job_id = "job-vision".into();
        fixture.index.fail_next.store(true, Ordering::Release);
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        let candidates = fixture
            .index
            .records
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let evidence = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                &candidates,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        assert!(
            evidence
                .iter()
                .all(|record| record.generation == 1 && record.record_kind == "chunk")
        );
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("retry");
        let candidates = fixture
            .index
            .records
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let evidence = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                &candidates,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        assert_eq!(
            evidence
                .iter()
                .filter(|record| record.record_kind == "pdf_image")
                .count(),
            2
        );
        assert!(evidence.iter().all(|record| record.generation == 2));
    }

    #[test]
    fn image_only_pdf_is_indexed_only_for_consented_gemma_and_unsupported_page_is_explicit() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        let mut pdf = Document::load_mem(&pdf_with_images()).unwrap();
        for page in [1, 2] {
            let page_id = pdf.get_pages()[&page];
            let drawing_id =
                pdf.add_object(Stream::new(dictionary! {}, b"q /Figure Do Q\n".to_vec()));
            pdf.get_object_mut(page_id)
                .unwrap()
                .as_dict_mut()
                .unwrap()
                .set("Contents", drawing_id);
        }

        pdf.get_object_mut(pdf.get_page_contents(pdf.get_pages()[&3])[0])
            .unwrap()
            .as_stream_mut()
            .unwrap()
            .content
            .clear();
        let mut bytes = vec![];
        pdf.save_to(&mut bytes).unwrap();
        document.bytes = bytes;
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::Excluded(_))
        ));
        document.job_id = "job-vision".into();
        document.pdf_images_consented = true;
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("JPEG-only evidence");
        assert_eq!(receipt.chunks, 2);
        let detail = fixture
            .catalog
            .job("job-vision")
            .unwrap()
            .unwrap()
            .detail
            .unwrap();
        assert!(
            detail.contains("page 3") && detail.contains("rendering is unsupported"),
            "{detail}"
        );
    }

    #[test]
    fn consented_flate_pdf_scan_is_indexed_with_page_provenance() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        let mut pdf = Document::load_mem(&pdf_with_images()).expect("load PDF");
        let page_id = pdf.get_pages()[&3];
        let image_id = {
            let (direct, inherited) = pdf.get_page_resources(page_id).expect("page resources");
            let resources = if let Some(direct) = direct {
                direct
            } else {
                pdf.get_dictionary(*inherited.first().expect("inherited resources"))
                    .expect("resource dictionary")
            };
            pdf.get_dict_in_dict(resources, b"XObject")
                .expect("XObjects")
                .get(b"Scan")
                .expect("scan")
                .as_reference()
                .expect("image reference")
        };
        let image = pdf
            .get_object_mut(image_id)
            .expect("scan")
            .as_stream_mut()
            .expect("image stream");
        image.dict.remove(b"Filter");
        image.dict.set("Height", 1_000);
        image.set_plain_content([255, 0, 0, 0, 255, 0].repeat(1_000));
        image.compress().expect("compress scan");
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes).expect("save PDF");
        document.bytes = bytes;

        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("consented scan");
        assert_eq!(receipt.chunks, 5);
        let record_ids = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let evidence = fixture
            .catalog
            .begin_read()
            .expect("read catalog")
            .filter_visible_candidates(
                &record_ids,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("visible evidence");
        assert!(evidence.iter().any(|record| {
            record.record_kind == "pdf_image"
                && record.media_type == "application/pdf"
                && record.provenance.contains("\"page_number\":3")
                && record.provenance.contains("\"image_index\":1")
        }));
        assert!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .detail
                .is_none()
        );

        let e5 = Fixture::new(healthy_resources());
        let mut text_only = e5.document("");
        text_only.media_type = "application/pdf".into();
        text_only.bytes = document.bytes;
        e5.coordinator
            .ingest(&text_only, &CancellationToken::new())
            .expect("default E5 PDF text");
        assert!(
            e5.index
                .records
                .lock()
                .expect("E5 index")
                .values()
                .all(|record| record.excerpt != "PDF page 3, image 1")
        );
    }

    #[test]
    fn e5_cannot_index_consented_pdf_images() {
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        document.bytes = pdf_with_images();
        assert!(matches!(
            fixture.coordinator.ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(detail)) if detail.contains("Gemma")
        ));
        assert!(fixture.index.records.lock().unwrap().is_empty());
    }

    #[test]
    fn pdf_with_more_images_than_the_former_cap_publishes_text_and_images() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        document.bytes = positioned_pdf_pages(&[
            "BT /F1 12 Tf 72 720 Td (Readable original methods for inventive problem solving.) Tj ET",
        ]);
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("original complete PDF");

        document.job_id = "job-former-image-cap".into();
        document.bytes = pdf_over_former_image_cap();
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("a PDF with more images than the former cap publishes its text and images");
        let retained_ids = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert!(!retained_ids.is_empty());
    }

    #[cfg(feature = "experimental-large-pdf")]
    #[test]
    fn isolated_pdf_text_publishes_atomically_and_rejects_partial_replacement() {
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        let bytes = positioned_pdf_pages(&[
            "BT /F1 12 Tf 72 720 Td (Synthetic complete page for isolated conversion.) Tj ET",
        ]);
        let outcome = fm_semantic_conversion::BaselineConverter::new()
            .convert(
                SourceContent::Bytes(&bytes),
                &DocumentMetadata::unknown().with_media_type("application/pdf"),
                &ConversionContext::new(),
            )
            .expect("convert small synthetic PDF");
        let converted = outcome.document().expect("complete PDF").clone();
        document.pdf_text = Some(PdfTextSource {
            content_hash: sha256_hex(&bytes),
            converted: converted.clone(),
            visual_stage: None,
        });
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("index isolated PDF text");
        let original_ids = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert!(!original_ids.is_empty());

        document.job_id = "job-partial-isolated-pdf".into();
        document.pdf_text.as_mut().unwrap().converted =
            fm_semantic_conversion::ConvertedDocument::new(
                converted.converter(),
                FormatKind::Pdf,
                converted.units().to_vec(),
                converted.warnings().to_vec(),
                vec![fm_semantic_conversion::Omission::ItemsDropped {
                    item: "page",
                    converted: 1,
                    total: 2,
                }],
            );
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        assert_eq!(
            fixture
                .index
                .records
                .lock()
                .expect("index")
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            original_ids
        );
    }

    #[cfg(feature = "experimental-large-pdf")]
    #[test]
    fn isolated_pdf_images_publish_distinct_page_images_without_partial_replacement() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        let hash = sha256_hex(b"synthetic staged source");
        let data = vec![0xff, 0xd8, 0xff, 0xd9];
        let image = fm_semantic_conversion::VisualAttachment {
            id: blake3::hash(&data).to_hex().to_string(),
            media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
            data,
            width: 2,
            height: 1,
            provenance: fm_semantic_conversion::VisualProvenance::PdfImage {
                page_number: 1,
                image_index: 0,
            },
            caption: None,
        };
        let second_data = vec![0xff, 0xd8, 0xff, 0xe0, 0xff, 0xd9];
        let second_image = fm_semantic_conversion::VisualAttachment {
            id: blake3::hash(&second_data).to_hex().to_string(),
            media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
            data: second_data,
            width: 2,
            height: 1,
            provenance: fm_semantic_conversion::VisualProvenance::PdfImage {
                page_number: 1,
                image_index: 1,
            },
            caption: None,
        };
        let stage =
            crate::pdf_text_child::staged_visual_fixture(&hash, &[vec![image, second_image]])
                .expect("validated anonymous stage");
        document.pdf_text = Some(PdfTextSource {
            content_hash: hash,
            converted: fm_semantic_conversion::ConvertedDocument::new(
                fm_semantic_conversion::BASELINE_CONVERTER_VERSION,
                FormatKind::Pdf,
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            visual_stage: Some(Arc::new(Mutex::new(stage))),
        });
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("publish both scanned PDF images");
        let original = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(original.len(), 2);
        let evidence = fixture
            .catalog
            .begin_read()
            .expect("catalog")
            .filter_visible_candidates(
                &original,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("visible evidence");
        assert!(
            evidence
                .iter()
                .all(|record| record.record_kind == "pdf_image")
        );
        assert!(
            evidence
                .iter()
                .any(|record| record.provenance.contains("\"image_index\":1"))
        );
        assert!(
            evidence
                .iter()
                .any(|record| record.provenance.contains("\"image_index\":2"))
        );
        assert!(
            evidence
                .iter()
                .all(|record| record.provenance.contains("\"page_number\":1"))
        );

        document.job_id = "failed-scanned-replacement".into();
        fixture.index.fail_next.store(true, Ordering::Release);
        assert!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new())
                .is_err()
        );
        document.job_id = "missing-stage-replacement".into();
        document.pdf_text.as_mut().expect("source").visual_stage = None;
        assert!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new())
                .is_err()
        );
        assert_eq!(
            fixture
                .index
                .records
                .lock()
                .expect("index")
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            original
        );
    }

    #[cfg(feature = "experimental-pdf-render")]
    #[test]
    fn rendered_pdf_page_is_published_as_rendered_not_embedded_evidence() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        let hash = sha256_hex(b"synthetic rendered source");
        let data = vec![0xff, 0xd8, 0xff, 0xd9];
        let image = fm_semantic_conversion::VisualAttachment {
            id: blake3::hash(&data).to_hex().to_string(),
            media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
            data,
            width: 2,
            height: 1,
            provenance: fm_semantic_conversion::VisualProvenance::PdfPageRender { page_number: 1 },
            caption: None,
        };
        let stage = crate::pdf_text_child::staged_visual_fixture(&hash, &[vec![image]])
            .expect("complete rendered page stage");
        document.pdf_text = Some(PdfTextSource {
            content_hash: hash,
            converted: fm_semantic_conversion::ConvertedDocument::new(
                fm_semantic_conversion::BASELINE_CONVERTER_VERSION,
                FormatKind::Pdf,
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            visual_stage: Some(Arc::new(Mutex::new(stage))),
        });
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("index consented rendered page");
        assert_eq!(receipt.chunks, 1);
        assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 1);
        let records = fixture.index.records.lock().unwrap();
        let evidence = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                &records.keys().cloned().collect::<Vec<_>>(),
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].record_kind, "pdf_image");
        assert!(
            evidence[0]
                .provenance
                .contains("\"kind\":\"pdfPageRender\"")
        );
        assert!(!evidence[0].provenance.contains("\"kind\":\"pdfImage\""));
    }

    #[cfg(feature = "experimental-large-pdf")]
    #[test]
    fn cpu_page_budget_limits_pdf_images_without_dropping_pdf_text() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        *fixture
            .embedder
            .cpu_pdf_image_page_budget
            .lock()
            .expect("CPU page budget") = Some(4);

        let page_contents = (1..=6)
            .map(|page| {
                format!(
                    "BT /F1 12 Tf 72 720 Td (Synthetic text remains indexed on page {page}.) Tj ET"
                )
            })
            .collect::<Vec<_>>();
        let page_contents = page_contents.iter().map(String::as_str).collect::<Vec<_>>();
        let source = positioned_pdf_pages(&page_contents);
        let converted = match fm_semantic_conversion::BaselineConverter::new()
            .convert(
                SourceContent::Bytes(&source),
                &DocumentMetadata::unknown().with_media_type("application/pdf"),
                &ConversionContext::new(),
            )
            .expect("convert PDF text")
        {
            ConversionOutcome::Converted(converted) => converted,
            outcome => panic!("unexpected conversion outcome: {outcome:?}"),
        };
        let hash = sha256_hex(&source);
        let pages = (1..=6)
            .map(|page| {
                let data = vec![0xff, 0xd8, 0xff, page as u8, 0xd9];
                vec![fm_semantic_conversion::VisualAttachment {
                    id: blake3::hash(&data).to_hex().to_string(),
                    media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
                    data,
                    width: 2,
                    height: 1,
                    provenance: fm_semantic_conversion::VisualProvenance::PdfImage {
                        page_number: page,
                        image_index: 0,
                    },
                    caption: None,
                }]
            })
            .collect::<Vec<_>>();
        let stage = crate::pdf_text_child::staged_visual_fixture(&hash, &pages)
            .expect("validated anonymous stage");
        document.pdf_text = Some(PdfTextSource {
            content_hash: hash,
            converted,
            visual_stage: Some(Arc::new(Mutex::new(stage))),
        });

        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("publish text and bounded page images");
        assert_eq!(
            *fixture.embedder.media_calls.lock().expect("media calls"),
            4
        );
        let records = fixture.index.records.lock().expect("index");
        assert_eq!(
            records
                .values()
                .filter(|record| record.content.is_empty())
                .count(),
            4
        );
        assert!(
            records
                .values()
                .any(|record| record.content.contains("page 6"))
        );
        drop(records);
        let job = fixture
            .catalog
            .job("job-a")
            .expect("read job")
            .expect("completed job");
        assert!(
            job.detail
                .as_deref()
                .is_some_and(|detail| detail.contains("images on 2 page(s) after the first 4"))
        );
        let record_ids = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let evidence = fixture
            .catalog
            .begin_read()
            .expect("reader")
            .filter_visible_candidates(
                &record_ids,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("visible PDF evidence");
        assert!(
            evidence
                .iter()
                .all(|item| item.pdf_image_skipped_pages == Some(2))
        );
    }

    #[cfg(feature = "experimental-large-pdf")]
    #[test]
    #[ignore = "requires generated 188.9 MB synthetic PDF and experimental worker binary"]
    fn large_synthetic_pdf_is_embedded_with_visible_first_and_last_page_citations() {
        let path = std::env::var_os("PROCYON_SYNTHETIC_PDF")
            .map(std::path::PathBuf::from)
            .expect("set PROCYON_SYNTHETIC_PDF to the generated text fixture");
        assert_eq!(path.file_name().unwrap(), "synthetic-354-page-text.pdf");
        let executable = std::env::var_os("PROCYON_PDF_CHILD_EXE")
            .map(std::path::PathBuf::from)
            .expect("set PROCYON_PDF_CHILD_EXE to the experimental worker binary");
        let source = std::fs::File::open(&path).expect("synthetic fixture");
        assert_eq!(source.metadata().unwrap().len(), 188_870_838);
        let mut spool = tempfile::tempfile().expect("anonymous spool");
        std::io::copy(&mut std::io::BufReader::new(source), &mut spool).expect("stream fixture");
        let digest = "b1e36f4b3e4664d00e09475372f9e90858aaef0adfab3762aaa0ea98cc4d2285";
        let converted = crate::pdf_text_child::convert_spool(
            &executable,
            &spool,
            digest,
            &CancellationToken::new(),
        )
        .expect("isolated conversion");
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_text = Some(PdfTextSource {
            content_hash: digest.into(),
            converted,
            visual_stage: None,
        });
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("atomic 354-page generation");
        let record_ids = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let evidence = fixture
            .catalog
            .begin_read()
            .expect("catalog")
            .filter_visible_candidates(
                &record_ids,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("visible evidence");
        assert_eq!(evidence.len(), 354);
        for page in [1, 354] {
            assert!(evidence.iter().any(|record| {
                record
                    .provenance
                    .contains(&format!("\"page_number\":{page}"))
                    && record
                        .content
                        .contains(&format!("Synthetic page {page} of 354:"))
            }));
        }
    }

    #[cfg(feature = "experimental-large-pdf")]
    #[test]
    #[ignore = "requires generated 174.2 MB synthetic scan and experimental worker binary"]
    fn large_synthetic_scan_publishes_all_page_image_evidence_atomically() {
        let path = std::env::var_os("PROCYON_SYNTHETIC_SCAN_PDF")
            .map(std::path::PathBuf::from)
            .expect("set PROCYON_SYNTHETIC_SCAN_PDF to the generated scan fixture");
        assert_eq!(path.file_name().unwrap(), "synthetic-354-page-scan.pdf");
        let executable = std::env::var_os("PROCYON_PDF_CHILD_EXE")
            .map(std::path::PathBuf::from)
            .expect("set PROCYON_PDF_CHILD_EXE to the experimental worker binary");
        let source = std::fs::File::open(&path).expect("synthetic fixture");
        assert_eq!(source.metadata().unwrap().len(), 174_224_803);
        let mut spool = tempfile::tempfile().expect("anonymous source spool");
        std::io::copy(&mut std::io::BufReader::new(source), &mut spool).expect("stream fixture");
        let digest = "d85243b5afaeb10f44e9f73f87424c656c53147d706e4a4643e2268c3bcb2e3e";
        let stage = crate::pdf_text_child::stage_spool_visual_pages(
            &executable,
            &spool,
            digest,
            &CancellationToken::new(),
        )
        .expect("complete page stage");
        assert_eq!(stage.page_count(), 354);
        let converted = crate::pdf_text_child::convert_spool_with_visual_stage(
            &executable,
            &spool,
            digest,
            &stage,
            &CancellationToken::new(),
        )
        .expect("verified image-only PDF");
        assert!(converted.units().is_empty());

        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        document.pdf_text = Some(PdfTextSource {
            content_hash: digest.into(),
            converted,
            visual_stage: Some(Arc::new(Mutex::new(stage))),
        });
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("publish scan pages in one generation");
        let ids = fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 354);
        let visible = fixture
            .catalog
            .begin_read()
            .expect("catalog")
            .filter_visible_candidates(
                &ids,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("visible PDF images");
        assert_eq!(visible.len(), 354);
        let pages = visible
            .iter()
            .map(|record| {
                assert_eq!(record.record_kind, "pdf_image");
                let provenance: serde_json::Value =
                    serde_json::from_str(&record.provenance).expect("page provenance");
                provenance["value"]["page_number"]
                    .as_u64()
                    .expect("page citation")
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(pages, (1..=354).collect());
    }

    #[cfg(feature = "experimental-pdf-render")]
    #[test]
    #[ignore = "requires generated 175.5 MB RLE scan and isolated worker with verified PDFium"]
    fn large_non_reusable_scan_publishes_rendered_page_evidence_atomically() {
        let path = std::env::var_os("PROCYON_SYNTHETIC_RLE_SCAN_PDF")
            .map(std::path::PathBuf::from)
            .expect("generated RLE fixture");
        assert_eq!(path.file_name().unwrap(), "synthetic-354-page-rle-scan.pdf");
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .canonicalize()
            .expect("workspace target");
        assert!(
            path.canonicalize()
                .expect("synthetic fixture")
                .starts_with(target)
        );
        let executable = std::env::var_os("PROCYON_PDF_CHILD_EXE")
            .map(std::path::PathBuf::from)
            .expect("isolated renderer worker executable");
        let source = std::fs::File::open(&path).expect("synthetic fixture");
        assert_eq!(source.metadata().unwrap().len(), 175_530_108);
        let digest = "f2e8e12f962f43b5e384dbb8a2648c8ce88213a9895bd11bb5e6fc7b350d3964";
        let stage = crate::pdf_text_child::stage_spool_visual_pages(
            &executable,
            &source,
            digest,
            &CancellationToken::new(),
        )
        .expect("complete 354-page rendered stage");
        assert_eq!(stage.page_count(), 354);
        let converted = crate::pdf_text_child::convert_spool_with_visual_stage(
            &executable,
            &source,
            digest,
            &stage,
            &CancellationToken::new(),
        )
        .expect("complete image-only scan");
        assert!(converted.units().is_empty());
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        document.pdf_text = Some(PdfTextSource {
            content_hash: digest.into(),
            converted,
            visual_stage: Some(Arc::new(Mutex::new(stage))),
        });
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("publish complete rendered generation");
        let complete_job = fixture.catalog.job(&document.job_id).unwrap().unwrap();
        assert_eq!((complete_job.completed, complete_job.total), (354, 354));
        let ids = fixture
            .index
            .records
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 354);
        let visible = fixture
            .catalog
            .begin_read()
            .unwrap()
            .filter_visible_candidates(
                &ids,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap();
        assert_eq!(visible.len(), 354);
        let pages = visible
            .iter()
            .map(|record| {
                assert_eq!(record.record_kind, "pdf_image");
                let provenance: serde_json::Value =
                    serde_json::from_str(&record.provenance).unwrap();
                assert_eq!(provenance["value"]["kind"], "pdfPageRender");
                provenance["value"]["page_number"].as_u64().unwrap()
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(pages, (1..=354).collect());

        document.job_id = "failed-rendered-replacement".into();
        fixture.index.fail_next.store(true, Ordering::Release);
        assert!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new())
                .is_err()
        );
        assert_eq!(
            fixture
                .index
                .records
                .lock()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            ids
        );
    }

    #[test]
    fn unsupported_image_only_pdf_does_not_claim_searchable_coverage() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        document.bytes = pdf_with_images();
        let mut pdf = Document::load_mem(&document.bytes).unwrap();
        for page in [1, 2] {
            let page_id = pdf.get_pages()[&page];
            pdf.get_object_mut(page_id)
                .unwrap()
                .as_dict_mut()
                .unwrap()
                .remove(b"Contents");
            let resource_id = pdf
                .get_object(page_id)
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"Resources")
                .unwrap()
                .as_reference()
                .unwrap();
            pdf.get_object_mut(resource_id)
                .unwrap()
                .as_dict_mut()
                .unwrap()
                .remove(b"XObject");
        }
        let mut bytes = vec![];
        pdf.save_to(&mut bytes).unwrap();
        document.bytes = bytes;
        let result = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new());
        assert!(matches!(result, Err(IngestionError::Excluded(detail))
            if detail.contains("3 pages omitted") && detail.contains("page rendering is unsupported")));
        assert!(fixture.index.records.lock().unwrap().is_empty());
    }

    #[test]
    fn inline_pdf_image_reports_missing_visual_evidence_without_hiding_text() {
        let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.pdf_images_consented = true;
        document.bytes = positioned_pdf(
            "BT /F1 12 Tf 72 720 Td (Synthetic page text remains searchable alongside an unsupported inline image and this paragraph provides enough meaningful words for indexing.) Tj ET\n\
             q BI /W 2 /H 1 /CS /RGB /BPC 8 ID abcdef EI Q",
        );
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("index text with an explicit visual omission");
        assert!(!fixture.index.records.lock().unwrap().is_empty());
        assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 0);
        let detail = fixture
            .catalog
            .job(&document.job_id)
            .unwrap()
            .unwrap()
            .detail
            .expect("coverage detail");
        assert!(detail.contains("1 page with missing visual evidence"));
        assert!(detail.contains("inline image"));
        assert!(!detail.contains("without searchable evidence"));
    }

    #[test]
    fn default_ingestion_uses_geometry_aware_docling_pdf_order() {
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = positioned_pdf(
            "BT /F1 12 Tf\n\
             1 0 0 1 330 720 Tm (Right column starts after the left column.) Tj\n\
             1 0 0 1 72 720 Tm (Left column starts first in reading order.) Tj\n\
             1 0 0 1 330 690 Tm (Right column continues after left finishes.) Tj\n\
             1 0 0 1 72 690 Tm (Left column continues before the right column.) Tj\n\
             ET\n",
        );

        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("ingest positioned PDF");

        let excerpt = fixture.visible_excerpt();
        assert!(
            excerpt.find("Left column starts").expect("left column")
                < excerpt.find("Right column starts").expect("right column")
        );
    }

    /// Page content whose text extracts as single-letter words, one line per
    /// repetition so every line stays on the page.
    fn damaged_pdf_page() -> String {
        let lines: String = (0..8)
            .map(|line| format!("(T A R G E T W e n e e d t o i n c r e a s e s {line}) Tj T*\n"))
            .collect();
        format!("BT /F1 12 Tf 72 720 Td 14 TL\n{lines}ET\n")
    }

    #[test]
    fn pdf_quality_gate_rejects_character_spaced_extraction_without_hiding_ordinary_text() {
        let damaged = "T A R G E T W e n e e d t o i n c r e a s e s a l e s ".repeat(8);
        assert!(is_corrupted_pdf_text(&damaged));
        assert!(!is_corrupted_pdf_text(
            &"The target is to increase sales by designing a better product. ".repeat(20)
        ));
        assert!(!is_corrupted_pdf_text("T A R G E T is a short heading."));
        assert!(!is_corrupted_pdf_text(
            &"技術革新の原理と手法を説明します。".repeat(20)
        ));
    }

    #[test]
    fn unreadable_pdf_does_not_publish_vectors() {
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = positioned_pdf(
            "BT /F1 12 Tf 72 720 Td (Readable methods for inventive problem solving.) Tj ET\n",
        );
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("initial readable PDF");
        assert!(!fixture.index.records.lock().unwrap().is_empty());

        document.bytes = positioned_pdf(&damaged_pdf_page());

        let outcome = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new());

        assert!(matches!(
            outcome,
            Err(IngestionError::PipelineFailed(ref detail)) if detail.contains("unreadable PDF")
        ));
        assert!(fixture.visible_excerpt().contains("Readable methods"));
    }

    #[test]
    fn corrupted_pdf_page_fails_entire_generation_without_partial_publication() {
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        let damaged_page = damaged_pdf_page();
        let readable_page =
            "BT /F1 12 Tf 72 720 Td (Inventive patterns solve technical contradictions.) Tj ET\n";
        document.bytes = positioned_pdf_pages(&[&damaged_page, readable_page]);

        let result = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new());

        let records = fixture.index.records.lock().unwrap();
        assert!(
            matches!(result, Err(IngestionError::PipelineFailed(ref detail)) if detail.contains("unreadable PDF"))
        );
        assert!(
            records.is_empty(),
            "no subset of PDF pages may be published"
        );
        assert!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .detail
                .unwrap()
                .contains("unreadable PDF")
        );
    }

    #[test]
    fn ocr_required_pdf_is_skipped_with_actionable_status() {
        let fixture = Fixture::new(healthy_resources());
        let mut document = fixture.document("");
        document.media_type = "application/pdf".into();
        document.bytes = positioned_pdf("");
        fixture
            .catalog
            .register_job(
                &document.job_id,
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
            )
            .expect("register job");

        let result = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new());

        assert!(
            matches!(result, Err(IngestionError::Excluded(ref detail)) if detail.contains("OCRmyPDF"))
        );
        let backend = PipelineIngestionBackend::new(Arc::clone(&fixture.coordinator));
        let status = backend
            .job("tenant-a", "library-a", "job-a")
            .expect("job status")
            .expect("persisted job");
        assert_eq!(status.phase, "skipped");
        assert!(
            status
                .error
                .as_deref()
                .is_some_and(|detail| detail.contains("Homebrew") && detail.contains("WSL"))
        );
    }

    #[test]
    fn ocr_required_update_preserves_previous_complete_generation() {
        let fixture = Fixture::new(healthy_resources());
        let document = fixture.document("previously searchable evidence");
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("initial ingestion");
        assert!(!fixture.index.records.lock().expect("records").is_empty());

        let mut scanned = document;
        scanned.media_type = "application/pdf".into();
        scanned.bytes = positioned_pdf("");
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&scanned, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));

        assert_eq!(fixture.visible_excerpt(), "previously searchable evidence");
    }

    #[test]
    fn changed_document_keeps_old_generation_visible_until_publication() {
        let fixture = Fixture::new(healthy_resources());
        fixture
            .coordinator
            .ingest(
                &fixture.document("first version"),
                &CancellationToken::new(),
            )
            .expect("initial ingestion");
        fixture.index.fail_next.store(true, Ordering::Release);

        let result = fixture.coordinator.ingest(
            &fixture.document("second version"),
            &CancellationToken::new(),
        );

        assert!(matches!(result, Err(IngestionError::PipelineFailed(_))));
        assert_eq!(fixture.visible_excerpt(), "first version");
        fixture
            .coordinator
            .ingest(
                &fixture.document("second version"),
                &CancellationToken::new(),
            )
            .expect("resume");
        assert_eq!(fixture.visible_excerpt(), "second version");
    }

    #[test]
    fn json_lines_are_converted_without_blobs_and_a_changed_file_replaces_the_generation() {
        let fixture = Fixture::new(healthy_resources());
        let blob = "QUJD".repeat(300);
        let mut first = fixture.document(&format!(
            "{{\"title\":\"Dam breach\",\"text\":\"Water rose overnight.\",\"image\":\"{blob}\"}}\n"
        ));
        first.media_type = "application/x-ndjson".into();
        fixture
            .coordinator
            .ingest(&first, &CancellationToken::new())
            .expect("initial ingestion");
        let excerpt = fixture.visible_excerpt();
        assert!(excerpt.contains("Water rose overnight."), "{excerpt}");
        assert!(!excerpt.contains("QUJD"));

        let mut second = fixture.document("{\"text\":\"Harvest report\"}\nnot json\n");
        second.media_type = "application/x-ndjson".into();
        fixture
            .coordinator
            .ingest(&second, &CancellationToken::new())
            .expect("changed ingestion");
        assert_eq!(fixture.visible_excerpt(), "Harvest report");
    }

    fn jsonl_feed(range: std::ops::RangeInclusive<u32>) -> String {
        range
            .map(|index| match index {
                7 => "not json at all\n".to_owned(),
                12 => "\n".to_owned(),
                _ => format!("{{\"title\":\"Story {index}\",\"text\":\"Body {index}\"}}\n"),
            })
            .collect()
    }

    fn ingest_jsonl_windows(
        fixture: &Fixture,
        source: &str,
        generation_tag: &str,
        max_lines: u32,
    ) -> u32 {
        let mut windower = fm_semantic_conversion::JsonlWindower::new(1_000_000, max_lines);
        let mut windows = windower.push(source.as_bytes());
        windows.extend(windower.finish());
        let count = u32::try_from(windows.len()).expect("window count");
        for window in windows {
            let mut document = fixture.document("");
            document.document_id = format!("document-{generation_tag}-w{}", window.index);
            document.job_id = format!("job-{generation_tag}-w{}", window.index);
            document.occurrence_id = JsonlWindowSet::occurrence_id("occurrence-a", window.index);
            document.media_type = "application/x-ndjson".into();
            document.bytes = window.bytes;
            document.jsonl_window = Some(JsonlWindowSet {
                set_id: "occurrence-a".into(),
                index: window.index,
                count,
                line: window.line,
                byte_offset: window.byte_offset,
                mapping: None,
            });
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new())
                .expect("window ingestion");
        }
        count
    }

    fn visible_jsonl_lines(fixture: &Fixture) -> Vec<(u64, u64)> {
        let records = fixture.index.records.lock().expect("records");
        let candidates = records.keys().cloned().collect::<Vec<_>>();
        let mut lines = fixture
            .catalog
            .begin_read()
            .expect("reader")
            .filter_visible_candidates(
                &candidates,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("evidence")
            .into_iter()
            .map(|evidence| {
                let provenance: serde_json::Value =
                    serde_json::from_str(&evidence.provenance).expect("provenance json");
                let record = &provenance["value"];
                assert_eq!(record["kind"], "jsonlRecord", "{provenance}");
                assert_eq!(evidence.source_id, "source-a");
                (
                    record["line"].as_u64().expect("line"),
                    record["byte_offset"].as_u64().expect("offset"),
                )
            })
            .collect::<Vec<_>>();
        lines.sort_unstable();
        lines
    }

    #[test]
    fn json_lines_windows_publish_absolute_line_provenance_and_prune_a_shorter_version() {
        let fixture = Fixture::new(healthy_resources());
        let source = jsonl_feed(1..=25);
        let mut offsets = std::collections::BTreeMap::new();
        let mut offset = 0_u64;
        for (index, line) in source.split_inclusive('\n').enumerate() {
            offsets.insert(index as u64 + 1, offset);
            offset += line.len() as u64;
        }

        let windows = ingest_jsonl_windows(&fixture, &source, "v1", 10);
        assert_eq!(windows, 3);
        let expected = (1..=25_u64)
            .filter(|line| *line != 7 && *line != 12)
            .map(|line| (line, offsets[&line]))
            .collect::<Vec<_>>();
        assert_eq!(visible_jsonl_lines(&fixture), expected);

        // A shorter edit: window 0 now holds 4 records; windows 1 and 2 must
        // disappear rather than keep serving records the file no longer has.
        let shorter = jsonl_feed(1..=4);
        assert_eq!(ingest_jsonl_windows(&fixture, &shorter, "v2", 10), 1);
        let after = visible_jsonl_lines(&fixture);
        assert_eq!(
            after,
            (1..=4_u64)
                .map(|line| (line, offsets[&line]))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_json_lines_window_without_records_replaces_its_earlier_records() {
        let fixture = Fixture::new(healthy_resources());
        ingest_jsonl_windows(&fixture, &jsonl_feed(1..=3), "v1", 100);
        assert_eq!(visible_jsonl_lines(&fixture).len(), 3);
        ingest_jsonl_windows(&fixture, "garbage\n\n", "v2", 100);
        assert!(visible_jsonl_lines(&fixture).is_empty());
    }

    #[test]
    fn inconsistent_json_lines_window_metadata_is_rejected_at_the_queue() {
        let metadata = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let good = metadata(&[
            ("jsonl_set", "occ"),
            ("jsonl_window", "1"),
            ("jsonl_windows", "3"),
            ("jsonl_line", "10"),
            ("jsonl_byte_offset", "99"),
        ]);
        let parsed = parse_jsonl_window(&good, "application/x-ndjson", "occ#w1")
            .expect("valid")
            .expect("window");
        assert_eq!(
            (parsed.index, parsed.count, parsed.line, parsed.byte_offset),
            (1, 3, 10, 99)
        );
        assert!(parse_jsonl_window(&good, "text/plain", "occ#w1").is_err());
        assert!(parse_jsonl_window(&good, "application/x-ndjson", "occ#w2").is_err());
        let beyond = metadata(&[
            ("jsonl_set", "occ"),
            ("jsonl_window", "3"),
            ("jsonl_windows", "3"),
            ("jsonl_line", "10"),
            ("jsonl_byte_offset", "99"),
        ]);
        assert!(parse_jsonl_window(&beyond, "application/x-ndjson", "occ#w3").is_err());
        assert_eq!(
            parse_jsonl_window(&metadata(&[]), "text/plain", "occ").expect("none"),
            None
        );
        let mut mapped = good.clone();
        mapped.insert(
            "jsonl_mapping".to_owned(),
            r#"{"title":"title","body":["text"],"keep":["viewsCount"]}"#.to_owned(),
        );
        let parsed = parse_jsonl_window(&mapped, "application/x-ndjson", "occ#w1")
            .expect("valid")
            .expect("window");
        let mapping = parsed.mapping.expect("mapping");
        assert_eq!(mapping.body, vec!["text".to_owned()]);
        assert_eq!(mapping.keep, vec!["viewsCount".to_owned()]);
        for bad in [r#"{"body":[]}"#, r#"{"nope":1}"#, "not json"] {
            mapped.insert("jsonl_mapping".to_owned(), bad.to_owned());
            assert!(
                parse_jsonl_window(&mapped, "application/x-ndjson", "occ#w1").is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn unreadable_pdf_page_does_not_replace_prior_complete_generation() {
        let fixture = Fixture::new(healthy_resources());
        let original = fixture.document("prior complete evidence");
        fixture
            .coordinator
            .ingest(&original, &CancellationToken::new())
            .expect("initial ingestion");

        let mut updated = original;
        updated.media_type = "application/pdf".into();
        let bytes = positioned_pdf_pages(&[
            "BT /F1 12 Tf 72 720 Td (first page) Tj ET",
            "BT /F1 12 Tf 72 720 Td (second page) Tj ET",
        ]);
        let mut pdf = Document::load_mem(&bytes).expect("PDF fixture");
        let page_id = pdf.get_pages()[&1];
        let content_id = pdf.get_page_contents(page_id)[0];
        let stream = pdf
            .get_object_mut(content_id)
            .expect("content")
            .as_stream_mut()
            .expect("stream");
        stream.content = vec![b' '; 17 * 1024 * 1024];
        stream.compress().expect("compress oversized page");
        updated.bytes.clear();
        pdf.save_to(&mut updated.bytes).expect("save update");

        assert!(matches!(
            fixture
                .coordinator
                .ingest(&updated, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        assert_eq!(fixture.visible_excerpt(), "prior complete evidence");
        assert_eq!(
            fixture.catalog.job(&updated.job_id).unwrap().unwrap().stage,
            "failed"
        );
    }

    #[test]
    fn text_budget_on_later_pdf_page_preserves_previous_complete_generation() {
        let mut fixture = Fixture::new(healthy_resources());
        let mut original = fixture.document("");
        original.media_type = "application/pdf".into();
        original.bytes = positioned_pdf(
            "BT /F1 12 Tf 72 720 Td (Readable methods for inventive problem solving.) Tj ET",
        );
        fixture
            .coordinator
            .ingest(&original, &CancellationToken::new())
            .expect("initial ingestion");

        let budgets = ConversionBudgets {
            max_output_chars: 32,
            ..ConversionBudgets::default()
        };
        Arc::get_mut(&mut fixture.coordinator)
            .expect("exclusive coordinator")
            .conversion_budgets = budgets;
        let mut updated = original;
        updated.media_type = "application/pdf".into();
        updated.bytes = positioned_pdf_pages(&[
            "BT /F1 12 Tf 72 720 Td (First page of updated evidence.) Tj ET",
            "BT /F1 12 Tf 72 720 Td (Second page must also be indexed.) Tj ET",
        ]);

        assert!(matches!(
            fixture
                .coordinator
                .ingest(&updated, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(ref detail))
                if detail.contains("PDF") && detail.contains("budget")
        ));
        assert!(fixture.visible_excerpt().contains("Readable methods"));
        assert_eq!(
            fixture.catalog.job(&updated.job_id).unwrap().unwrap().stage,
            "failed"
        );
    }

    #[test]
    fn unchanged_document_is_not_ingested_again() {
        let fixture = Fixture::new(healthy_resources());
        let first = fixture.document("stable evidence");
        let published = fixture
            .coordinator
            .ingest(&first, &CancellationToken::new())
            .expect("first");
        let tenant = &first.tenant_id;

        let mut again = fixture.document("stable evidence");
        again.job_id = "job-again".into();
        let repeated = fixture
            .coordinator
            .ingest(&again, &CancellationToken::new())
            .expect("repeat");
        assert_eq!(repeated.generation, published.generation);
        assert_eq!(repeated.embedded, 0);
        assert_eq!(repeated.chunks, published.chunks);
        assert_eq!(
            fixture
                .catalog
                .next_generation(tenant, &first.library_id, &first.document_id)
                .expect("next"),
            published.generation + 1,
            "no new generation was staged for identical input"
        );

        // A changed title, or other changed input, is ingested for real.
        let mut retitled = fixture.document("stable evidence");
        retitled.job_id = "job-retitled".into();
        retitled.title = Some("A new title".into());
        let changed = fixture
            .coordinator
            .ingest(&retitled, &CancellationToken::new())
            .expect("retitled");
        assert!(changed.generation > published.generation);
    }

    #[test]
    fn a_matching_stamp_lets_the_host_skip_reading_an_unchanged_file() {
        let fixture = Fixture::new(healthy_resources());
        let mut first = fixture.document("stable evidence");
        first.stat_stamp = Some("15:1000".into());
        assert!(
            !fixture.coordinator.unchanged_by_stat(&first).unwrap(),
            "nothing is published yet"
        );
        fixture
            .coordinator
            .ingest(&first, &CancellationToken::new())
            .expect("first");
        assert!(fixture.coordinator.unchanged_by_stat(&first).unwrap());

        let mut resized = fixture.document("stable evidence");
        resized.stat_stamp = Some("16:1000".into());
        assert!(!fixture.coordinator.unchanged_by_stat(&resized).unwrap());
        let mut unstamped = fixture.document("stable evidence");
        unstamped.stat_stamp = None;
        assert!(!fixture.coordinator.unchanged_by_stat(&unstamped).unwrap());

        // A touched file has a new stamp but the same bytes: ingesting it recognises the content
        // and remembers the new stamp, so the next scan can skip it.
        let mut touched = fixture.document("stable evidence");
        touched.job_id = "job-touched".into();
        touched.stat_stamp = Some("15:2000".into());
        assert!(!fixture.coordinator.unchanged_by_stat(&touched).unwrap());
        let receipt = fixture
            .coordinator
            .ingest(&touched, &CancellationToken::new())
            .expect("touched");
        assert_eq!(receipt.embedded, 0);
        assert!(fixture.coordinator.unchanged_by_stat(&touched).unwrap());

        // Other changed input (a new title) is not unchanged even with the same stamp.
        let mut retitled = fixture.document("stable evidence");
        retitled.stat_stamp = Some("15:2000".into());
        retitled.title = Some("Another title".into());
        assert!(!fixture.coordinator.unchanged_by_stat(&retitled).unwrap());
    }

    #[test]
    fn identical_chunk_reuses_cached_vector_after_a_move() {
        let fixture = Fixture::new(healthy_resources());
        let first = fixture.document("same content");
        fixture
            .coordinator
            .ingest(&first, &CancellationToken::new())
            .expect("first");
        let mut moved = fixture.document("same content");
        moved.job_id = "job-b".into();
        moved.document_id = "document-b".into();
        moved.occurrence_id = "occurrence-b".into();
        moved.source_id = "source-moved".into();
        let receipt = fixture
            .coordinator
            .ingest(&moved, &CancellationToken::new())
            .expect("moved");

        assert_eq!(receipt.embedded, 0);
        assert_eq!(receipt.reused, receipt.chunks);
        assert_eq!(*fixture.embedder.calls.lock().expect("calls"), 1);
    }

    #[test]
    fn localized_edit_reuses_unchanged_chunk_vectors() {
        let fixture = Fixture::new(healthy_resources());
        let stable = "stable ".repeat(500);
        let changed = "before ".repeat(500);
        let first = format!("# Stable\n\n{stable}\n\n# Changed\n\n{changed}");
        let first_receipt = fixture
            .coordinator
            .ingest(&fixture.document(&first), &CancellationToken::new())
            .expect("first");
        assert!(first_receipt.chunks > 1);

        let second = format!(
            "# Stable\n\n{stable}\n\n# Changed\n\n{}",
            "after ".repeat(500)
        );
        let mut document = fixture.document(&second);
        document.job_id = "job-local-edit".into();
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("localized edit");

        assert!(receipt.reused > 0);
        assert!(receipt.embedded > 0);
        assert!(receipt.embedded < receipt.chunks);
    }

    #[test]
    fn interrupted_embedding_reuses_durable_batch_checkpoints() {
        let fixture = Fixture::new(healthy_resources());
        let document = fixture.document(&"semantic evidence ".repeat(10_000));
        *fixture
            .embedder
            .remaining_before_failure
            .lock()
            .expect("failure lock") = Some(EMBEDDING_CHECKPOINT_INPUTS);

        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        assert_eq!(
            *fixture.embedder.calls.lock().expect("calls"),
            EMBEDDING_CHECKPOINT_INPUTS
        );

        *fixture
            .embedder
            .remaining_before_failure
            .lock()
            .expect("failure lock") = None;
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("resumed ingestion");

        assert!(receipt.chunks > EMBEDDING_CHECKPOINT_INPUTS);
        assert!(receipt.reused >= EMBEDDING_CHECKPOINT_INPUTS);
        assert_eq!(
            *fixture.embedder.calls.lock().expect("calls"),
            EMBEDDING_CHECKPOINT_INPUTS + receipt.embedded
        );
    }

    #[test]
    fn repeated_cancellation_does_not_exhaust_a_document_retry_budget() {
        let fixture = Fixture::new(healthy_resources());
        let document = fixture.document("A complete synthetic document");
        for _ in 0..4 {
            let cancellation = CancellationToken::new();
            cancellation.cancel();
            assert!(matches!(
                fixture.coordinator.ingest(&document, &cancellation),
                Err(IngestionError::Cancelled)
            ));
            assert_eq!(
                fixture
                    .catalog
                    .job(&document.job_id)
                    .unwrap()
                    .unwrap()
                    .attempts,
                0,
                "a cancelled attempt must not consume the failure budget"
            );
        }
        let receipt = fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("cancelled work remains resumable");
        assert!(receipt.chunks > 0);
        assert_eq!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .attempts,
            1
        );
    }

    #[test]
    fn cancelling_between_failures_does_not_reset_the_failure_limit() {
        let fixture = Fixture::new(healthy_resources());
        let document = fixture.document("Synthetic document");
        *fixture
            .embedder
            .remaining_before_failure
            .lock()
            .expect("failure lock") = Some(0);

        for failures in 1..=3 {
            assert!(matches!(
                fixture
                    .coordinator
                    .ingest(&document, &CancellationToken::new()),
                Err(IngestionError::PipelineFailed(_))
            ));
            assert_eq!(
                fixture
                    .catalog
                    .job(&document.job_id)
                    .unwrap()
                    .unwrap()
                    .attempts,
                failures
            );
            if failures < 3 {
                let cancellation = CancellationToken::new();
                cancellation.cancel();
                assert!(matches!(
                    fixture.coordinator.ingest(&document, &cancellation),
                    Err(IngestionError::Cancelled)
                ));
                assert_eq!(
                    fixture
                        .catalog
                        .job(&document.job_id)
                        .unwrap()
                        .unwrap()
                        .attempts,
                    failures
                );
            }
        }
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::RetryExhausted)
        ));
    }

    #[test]
    fn repeated_resource_pause_keeps_a_document_resumable() {
        let fixture = Fixture::new(healthy_resources());
        let document = fixture.document("Synthetic document");
        fixture.coordinator.pause();
        for _ in 0..4 {
            assert!(matches!(
                fixture
                    .coordinator
                    .ingest(&document, &CancellationToken::new()),
                Err(IngestionError::Paused(_))
            ));
            assert_eq!(
                fixture
                    .catalog
                    .job(&document.job_id)
                    .unwrap()
                    .unwrap()
                    .attempts,
                0
            );
        }
        fixture.coordinator.resume();
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("resumed work succeeds");
    }

    #[test]
    fn low_disk_and_interactive_queries_pause_before_source_processing() {
        let low_disk = Fixture::new(ResourceState {
            available_disk_bytes: 1,
            ..healthy_resources()
        });
        assert!(matches!(
            low_disk.coordinator.ingest(
                &low_disk.document("content"),
                &CancellationToken::new()
            ),
            Err(IngestionError::Paused(reason)) if reason.contains("disk")
        ));

        let fixture = Fixture::new(healthy_resources());
        let guard = fixture.coordinator.priority.begin_query();
        assert!(matches!(
            fixture.coordinator.ingest(
                &fixture.document("content"),
                &CancellationToken::new()
            ),
            Err(IngestionError::Paused(reason)) if reason.contains("query")
        ));
        drop(guard);

        for resources in [
            ResourceState {
                on_battery: true,
                battery_percent: Some(10),
                ..healthy_resources()
            },
            ResourceState {
                thermal_pressure: true,
                ..healthy_resources()
            },
        ] {
            let constrained = Fixture::new(resources);
            assert!(matches!(
                constrained
                    .coordinator
                    .ingest(&constrained.document("content"), &CancellationToken::new()),
                Err(IngestionError::Paused(_))
            ));
        }
    }

    #[test]
    fn cancelled_job_is_durable_and_emits_no_content() {
        let fixture = Fixture::new(healthy_resources());
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&fixture.document("secret content"), &cancellation),
            Err(IngestionError::Cancelled)
        ));
        assert_eq!(
            fixture
                .catalog
                .job("job-a")
                .expect("job")
                .expect("persisted")
                .stage,
            "cancelled"
        );
    }

    #[test]
    fn index_selection_remains_measurement_driven() {
        assert_eq!(choose_index_kind(100, 100), VectorIndexKind::Flat);
        assert_eq!(choose_index_kind(101, 100), VectorIndexKind::Hnsw);
    }

    #[test]
    fn failed_jobs_have_bounded_retries_and_explicit_skip() {
        let fixture = Fixture::new(healthy_resources());
        let document = fixture.document("content");
        fixture.index.fail_next.store(true, Ordering::Release);
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        fixture.index.fail_next.store(true, Ordering::Release);
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        fixture.index.fail_next.store(true, Ordering::Release);
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::RetryExhausted)
        ));

        fixture.coordinator.skip("job-a").expect("skip failed job");
        let job = fixture
            .catalog
            .job("job-a")
            .expect("job read")
            .expect("persisted job");
        assert_eq!(job.stage, "skipped");
        assert_eq!(job.attempts, 3);
        assert!(matches!(
            fixture.coordinator.skip("job-a"),
            Err(IngestionError::JobNotSkippable { .. })
        ));
    }

    #[test]
    fn deleting_an_occurrence_removes_authoritative_and_derived_records() {
        let fixture = Fixture::new(healthy_resources());
        fixture
            .coordinator
            .ingest(
                &fixture.document("deleted content"),
                &CancellationToken::new(),
            )
            .expect("ingestion");

        fixture
            .coordinator
            .delete_occurrence("delete-job", "occurrence-a")
            .expect("deletion");

        assert!(fixture.index.records.lock().expect("records").is_empty());
        assert_eq!(
            fixture
                .catalog
                .job("delete-job")
                .expect("job")
                .expect("persisted")
                .stage,
            "complete"
        );
    }

    #[test]
    fn protocol_backend_queues_durable_scoped_jobs() {
        let fixture = Fixture::new(healthy_resources());
        let backend = PipelineIngestionBackend::new(Arc::clone(&fixture.coordinator));
        let job_id = backend
            .enqueue(
                WorkerIngestionInput {
                    job_id: "protocol-job".into(),
                    tenant_id: "tenant-a".into(),
                    library_id: "library-a".into(),
                    document_id: "protocol-document".into(),
                    media_type: "text/plain".into(),
                    pdf_images_consented: false,
                    metadata: [
                        ("occurrence_id".into(), "protocol-occurrence".into()),
                        ("source_id".into(), "opaque-source".into()),
                        ("root_id".into(), "root-a".into()),
                    ]
                    .into_iter()
                    .collect(),
                    content: b"protocol content".to_vec(),
                    #[cfg(feature = "experimental-large-pdf")]
                    pdf_text: None,
                },
                CancellationToken::new(),
            )
            .expect("queue");
        assert_eq!(job_id, "protocol-job");

        let mut completed = None;
        for _ in 0..1_000 {
            let job = backend
                .job("tenant-a", "library-a", &job_id)
                .expect("job read")
                .expect("scoped job");
            if job.state == IngestionState::Completed {
                completed = Some(job);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(completed.expect("job completion").phase, "complete");
        assert!(
            backend
                .job("tenant-b", "library-a", &job_id)
                .expect("cross-tenant read")
                .is_none()
        );
    }

    #[test]
    fn every_interrupted_stage_replays_to_one_complete_generation() {
        for stage in [
            IngestionStage::Discovered,
            IngestionStage::Hashing,
            IngestionStage::Converting,
            IngestionStage::Chunking,
            IngestionStage::Embedding,
            IngestionStage::Staging,
            IngestionStage::Publishing,
            IngestionStage::Deleting,
            IngestionStage::Paused,
            IngestionStage::Cancelled,
            IngestionStage::Failed,
        ] {
            let fixture = Fixture::new(healthy_resources());
            fixture
                .catalog
                .upsert_job("job-a", stage.as_str(), 0, Some("interrupted"))
                .expect("interrupted stage");

            let receipt = fixture
                .coordinator
                .ingest(&fixture.document("replayed"), &CancellationToken::new())
                .expect("replay");

            assert_eq!(receipt.generation, 1, "stage {}", stage.as_str());
            assert_eq!(
                fixture
                    .catalog
                    .job("job-a")
                    .expect("job")
                    .expect("persisted")
                    .stage,
                "complete"
            );
        }
    }
}
