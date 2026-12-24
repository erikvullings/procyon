use super::*;

pub(crate) const EMBEDDING_CHECKPOINT_INPUTS: usize = 8;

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
    /// Mapping for a whole JSON Lines document. Windowed documents use the
    /// mapping on `jsonl_window`; this field also supports direct whole-file
    /// ingestion without requiring a synthetic window.
    pub jsonl_mapping: Option<fm_semantic_conversion::JsonlFieldMapping>,
    /// The source file's size and modification time as the host stamped it, when supplied.
    pub stat_stamp: Option<String>,
    /// Verified, isolated text conversion instead of source bytes.
    #[cfg(feature = "experimental-large-pdf")]
    pub pdf_text: Option<PdfTextSource>,
}

impl IngestionDocument {
    /// Returns the mapping that governs this document. A window is authoritative;
    /// the whole-file field is only for direct ingestion without a window.
    pub(crate) fn effective_jsonl_mapping(
        &self,
    ) -> Option<&fm_semantic_conversion::JsonlFieldMapping> {
        if let Some(window) = &self.jsonl_window {
            window.mapping.as_ref()
        } else {
            self.jsonl_mapping.as_ref()
        }
    }

    /// Validates the mapping that will actually be used for conversion and signatures.
    pub(crate) fn validate_jsonl_mapping(&self) -> Result<(), String> {
        if let Some(mapping) = self.effective_jsonl_mapping() {
            mapping.validate()?;
        }
        Ok(())
    }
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
    pub(crate) active_queries: Arc<AtomicUsize>,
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

    pub(crate) fn query_active(&self) -> bool {
        self.active_queries.load(Ordering::Acquire) != 0
    }
}

/// RAII query-priority lease.
pub struct InteractiveQueryGuard {
    pub(crate) priority: InteractivePriority,
}

impl Drop for InteractiveQueryGuard {
    fn drop(&mut self) {
        self.priority.active_queries.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Worker-side conversion, embedding, and atomic publication coordinator.
pub struct IngestionCoordinator {
    pub(crate) catalog: SemanticCatalog,
    pub(crate) converter: Arc<dyn DocumentConverter>,
    pub(crate) conversion_budgets: ConversionBudgets,
    pub(crate) embedder: Arc<dyn EmbeddingProvider>,
    pub(crate) index: Arc<dyn DerivedIndex>,
    pub(crate) resources: Arc<dyn ResourceProbe>,
    pub(crate) events: Arc<dyn IngestionEventSink>,
    pub(crate) priority: InteractivePriority,
    pub(crate) paused: AtomicBool,
    pub(crate) minimum_free_bytes: u64,
    pub(crate) maximum_attempts: u32,
}

/// Queue adapter connecting the versioned IPC feed to the durable pipeline.
pub struct PipelineIngestionBackend {
    pub(crate) coordinator: Arc<IngestionCoordinator>,
    pub(crate) library_manifest: Option<LibraryIndexManifest>,
}
