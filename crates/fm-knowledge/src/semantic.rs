//! Optional semantic capability boundary.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fm_semantic_protocol::{FrameError, MAX_PDF_INGESTION_BYTES, MAX_STREAM_BYTES, v1::ErrorCode};
use fm_semantic_worker::{WorkerClient, WorkerConnector};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::Mutex as AsyncMutex;

pub use fm_semantic_worker::{
    Endpoint as SemanticWorkerEndpoint, LaunchSecret as SemanticWorkerSecret,
};

/// Health of the optional semantic worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticHealth {
    /// Ready to accept work.
    Serving,
    /// Alive but temporarily degraded.
    Degraded,
    /// Finishing active work before shutdown.
    Draining,
}

/// Actionable failures from the optional semantic capability.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SemanticError {
    /// No semantic capability was configured, or its worker cannot be reached.
    #[error("semantic capability is unavailable")]
    Unavailable,
    /// The worker rejected the session secret.
    #[error("semantic worker authentication was rejected")]
    AuthenticationRejected,
    /// The configured worker authentication material is invalid.
    #[error("semantic worker authentication is misconfigured")]
    AuthenticationConfiguration,
    /// The host application must be updated for protocol compatibility.
    #[error("semantic client update required: {0}")]
    ClientUpdateRequired(String),
    /// The semantic worker must be updated for protocol compatibility.
    #[error("semantic worker update required: {0}")]
    WorkerUpdateRequired(String),
    /// A negotiated resource limit was exceeded.
    #[error("semantic resource limit exceeded: {0}")]
    LimitExceeded(String),
    /// A semantic request exceeded its deadline.
    #[error("semantic request deadline exceeded: {0}")]
    DeadlineExceeded(String),
    /// The semantic operation was cancelled.
    #[error("semantic operation was cancelled")]
    Cancelled,
    /// Other Procyon clients are still using the shared worker.
    #[error("semantic worker shutdown requires {remaining_clients} other client(s) to disconnect")]
    ShutdownBlocked {
        /// Number of other clients that must disconnect before retrying.
        remaining_clients: u32,
    },
    /// The caller supplied an invalid or unknown semantic request.
    #[error("invalid semantic request: {0}")]
    InvalidRequest(String),
    /// The worker reported an operation failure.
    #[error("semantic worker failed: {0}")]
    WorkerFailure(String),
    /// The worker violated the negotiated protocol.
    #[error("semantic worker returned an invalid protocol response")]
    ProtocolViolation,
}

impl From<fm_semantic_worker::ClientError> for SemanticError {
    fn from(error: fm_semantic_worker::ClientError) -> Self {
        match error {
            fm_semantic_worker::ClientError::Io(_) => Self::Unavailable,
            fm_semantic_worker::ClientError::Frame(frame) => match frame {
                FrameError::Io(_) => Self::Unavailable,
                FrameError::TooLarge { .. } => {
                    Self::LimitExceeded("semantic message exceeds size limit".to_owned())
                }
                FrameError::Decode(_) => Self::ProtocolViolation,
            },
            fm_semantic_worker::ClientError::Unauthenticated => Self::AuthenticationRejected,
            fm_semantic_worker::ClientError::Incompatible { code, message } => match code {
                ErrorCode::ClientUpdateRequired => Self::ClientUpdateRequired(message),
                ErrorCode::WorkerUpdateRequired => Self::WorkerUpdateRequired(message),
                _ => Self::ProtocolViolation,
            },
            fm_semantic_worker::ClientError::Remote { code, message } => {
                map_remote_error(code, message)
            }
            fm_semantic_worker::ClientError::Disconnected => Self::Unavailable,
            fm_semantic_worker::ClientError::UnexpectedResponse => Self::ProtocolViolation,
            fm_semantic_worker::ClientError::ShutdownBlocked { remaining_clients } => {
                Self::ShutdownBlocked { remaining_clients }
            }
            // A rolling-compatible worker may simply not implement an optional
            // capability. That is an availability fact, not a protocol fault.
            fm_semantic_worker::ClientError::CapabilityUnavailable { .. } => Self::Unavailable,
            fm_semantic_worker::ClientError::InsecureEndpoint => Self::AuthenticationConfiguration,
            fm_semantic_worker::ClientError::InvalidNegotiatedLimits(_) => Self::ProtocolViolation,
            fm_semantic_worker::ClientError::InvalidNegotiatedVersion => Self::ProtocolViolation,
            fm_semantic_worker::ClientError::InvalidSecretFile => Self::AuthenticationConfiguration,
            fm_semantic_worker::ClientError::InvalidDeveloperModelPack(message) => {
                Self::WorkerFailure(message)
            }
            fm_semantic_worker::ClientError::InvalidManagedComponents(message) => {
                Self::WorkerFailure(message)
            }
            fm_semantic_worker::ClientError::ShutdownTimedOut => {
                Self::WorkerFailure("worker did not stop within the shutdown deadline".to_owned())
            }
        }
    }
}

fn map_remote_error(code: ErrorCode, message: String) -> SemanticError {
    match code {
        ErrorCode::Unspecified => SemanticError::ProtocolViolation,
        ErrorCode::Unauthenticated => SemanticError::AuthenticationRejected,
        ErrorCode::LimitExceeded => SemanticError::LimitExceeded(message),
        ErrorCode::DeadlineExceeded => SemanticError::DeadlineExceeded(message),
        ErrorCode::InvalidRequest => SemanticError::InvalidRequest(message),
        ErrorCode::ClientUpdateRequired => SemanticError::ClientUpdateRequired(message),
        ErrorCode::WorkerUpdateRequired => SemanticError::WorkerUpdateRequired(message),
        ErrorCode::Cancelled => SemanticError::Cancelled,
        ErrorCode::Unavailable => SemanticError::Unavailable,
        ErrorCode::Internal => SemanticError::WorkerFailure(message),
    }
}

macro_rules! opaque_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// Creates an identifier without interpreting its contents.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            /// Returns the opaque identifier value.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self::new(value)
            }
        }
    };
}

opaque_id!(
    /// Opaque tenant identifier.
    TenantId
);
opaque_id!(
    /// Opaque library identifier within a tenant.
    LibraryId
);
opaque_id!(
    /// Opaque document identifier within a library.
    DocumentId
);
opaque_id!(
    /// Opaque semantic request or operation identifier.
    SemanticOperationId
);
opaque_id!(
    /// Opaque ingestion job identifier.
    SemanticJobId
);

/// Tenant and library ownership of a semantic operation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticScope {
    /// Tenant owning the operation.
    pub tenant_id: TenantId,
    /// Library within the tenant.
    pub library_id: LibraryId,
}

impl SemanticScope {
    /// Creates a tenant/library scope.
    #[must_use]
    pub const fn new(tenant_id: TenantId, library_id: LibraryId) -> Self {
        Self {
            tenant_id,
            library_id,
        }
    }
}

/// One provider-neutral document to ingest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentIngestion {
    /// Tenant and library owning the document.
    pub scope: SemanticScope,
    /// Opaque identifier used for correlation and cancellation.
    pub operation_id: SemanticOperationId,
    /// Opaque document identifier.
    pub document_id: DocumentId,
    /// Structured metadata stored with the document.
    pub metadata: BTreeMap<String, String>,
    /// IANA media type of the byte stream.
    pub media_type: String,
    /// Host-authorized PDF image consent from the immutable library policy.
    pub pdf_images_consented: bool,
    /// Provider-supplied document bytes.
    pub content: Vec<u8>,
}

/// Immutable, host-authorized PDF source streamed without a per-workspace byte clone.
pub struct PdfStreamIngestion<'source> {
    /// Tenant and library owning the document.
    pub scope: SemanticScope,
    /// Opaque request identity for cancellation.
    pub operation_id: SemanticOperationId,
    /// Opaque document identity.
    pub document_id: DocumentId,
    /// Structured source metadata.
    pub metadata: BTreeMap<String, String>,
    /// Host-authorized immutable PDF image consent.
    pub pdf_images_consented: bool,
    /// Source byte count measured while reading the provider.
    pub content_bytes: u64,
    /// SHA-256 of those exact source bytes.
    pub content_sha256: [u8; 32],
    /// Provider-neutral bounded source reader.
    pub reader: &'source mut (dyn AsyncRead + Send + Unpin),
}

/// One scoped semantic query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticQuery {
    /// Tenant and library to search.
    pub scope: SemanticScope,
    /// Opaque identifier used for correlation and cancellation.
    pub request_id: SemanticOperationId,
    /// Query text interpreted by the capability.
    pub text: String,
    /// Optional stable concept-folder query over published annotations.
    pub concept: Option<SemanticConceptQuery>,
    /// Maximum number of results to return.
    pub maximum_results: u32,
}

/// Pre-authorized and hierarchy-expanded concept query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticConceptQuery {
    /// Attached vocabulary identity.
    pub vocabulary_id: String,
    /// Stable selected and expanded concept URIs.
    pub concept_uris: Vec<String>,
    /// Optional enrolled-root filter.
    pub root_id: Option<String>,
    /// Optional workspace filter.
    pub workspace_id: Option<String>,
    /// Include unavailable sources for honest stale browsing.
    pub include_unavailable: bool,
    /// Stable paging offset.
    pub offset: u64,
}

/// One provider-neutral semantic query result.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticSearchResult {
    /// Opaque document identifier.
    pub document_id: DocumentId,
    /// Capability-assigned relevance score.
    pub score: f64,
    /// Structured document metadata.
    pub metadata: BTreeMap<String, String>,
    /// Bounded matching excerpt.
    pub excerpt: String,
}

/// Lifecycle state of an ingestion job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticIngestionState {
    /// Waiting for execution.
    Pending,
    /// Currently executing.
    Running,
    /// Finished successfully.
    Completed,
    /// Finished with an error.
    Failed,
    /// Cancelled before completion.
    Cancelled,
    /// Intentionally excluded from the derived index.
    Skipped,
}

/// Current state of one scoped ingestion job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIngestionJob {
    /// Opaque job identifier.
    pub job_id: SemanticJobId,
    /// Opaque document identifier.
    pub document_id: DocumentId,
    /// Current lifecycle state.
    pub state: SemanticIngestionState,
    /// Completed phase work units reported by the worker.
    pub completed_units: u64,
    /// Sanitized failure or exclusion detail, when present.
    pub detail: Option<String>,
    /// Invalid JSON Lines facet values, grouped by key.
    pub invalid_facet_counts: BTreeMap<String, u64>,
}

/// One scoped semantic progress event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticProgressEvent {
    /// Opaque operation or job identifier.
    pub operation_id: SemanticOperationId,
    /// Stable machine-readable phase.
    pub phase: String,
}

/// One photo-vector operation (task 0425). Photos are identified by opaque ids only: the worker
/// never receives a path or a name.
#[derive(Debug, Clone, PartialEq)]
pub enum PhotoVectorOperation {
    /// Embeds one reduced image and stores its vector, replacing an earlier one.
    Embed {
        /// Opaque photo id.
        photo_id: String,
        /// Media type of `content` (`image/jpeg`, `image/png` or `image/webp`).
        media_type: String,
        /// Bounded reduced-image bytes.
        content: Vec<u8>,
        /// Source modification time in Unix milliseconds.
        modified_at_ms: i64,
    },
    /// Embeds a photo's caption text with the library's own text model and stores it, replacing
    /// an earlier one. Works on every library; hosts keep these in a scope of their own.
    EmbedText {
        /// Opaque photo id.
        photo_id: String,
        /// Description, keywords and names as one text.
        text: String,
    },
    /// Deletes vectors; unknown ids are ignored.
    Delete {
        /// Opaque photo ids.
        photo_ids: Vec<String>,
    },
    /// Embeds `query` into the shared text/image space and returns the nearest photos.
    Search {
        /// Query text.
        query: String,
        /// Most hits wanted.
        maximum_results: u32,
    },
    /// The photos nearest to a stored photo, without the photo itself (task 0433).
    Neighbours {
        /// Opaque id of a photo whose vector is stored.
        photo_id: String,
        /// Most hits wanted.
        maximum_results: u32,
    },
    /// Scores stored photos against label texts: the cosine similarity of each photo vector
    /// with each label embedded as text (task 0433). The labels' vectors are computed once per
    /// model by the worker.
    LabelScores {
        /// Opaque photo ids (at most 64).
        photo_ids: Vec<String>,
        /// Label texts; the answer is aligned with this list.
        labels: Vec<String>,
    },
    /// Clusters the stored image vectors of many photos (k-means, `k` chosen by silhouette in
    /// `min_clusters..=max_clusters`) and names one representative per cluster.
    Cluster {
        /// Opaque photo ids (at most 5000); ids without a stored vector are omitted.
        photo_ids: Vec<String>,
        /// Smallest `k` to try.
        min_clusters: u32,
        /// Largest `k` to try (the worker clamps it to half the photos).
        max_clusters: u32,
        /// K-means iterations per `k`.
        max_iterations: u32,
        /// Deterministic seed.
        seed: u64,
        /// Multiplier of each photo's unit-length image vector in its feature vector.
        image_weight: f32,
        /// Extra, already weighted features per photo id (tag and time features); equal lengths.
        extra_features: Vec<(String, Vec<f32>)>,
    },
    /// Detects and embeds the faces of one reduced image and stores the face vectors under
    /// `<photo_id>-f<n>` in the faces collection (task 0427). Needs the faces component.
    FaceDetect {
        /// Opaque photo id.
        photo_id: String,
        /// Bounded reduced-image bytes.
        content: Vec<u8>,
        /// Faces an earlier run stored under this photo id.
        previous_faces: u32,
    },
    /// The faces nearest to a stored face, without the face itself (task 0427).
    FaceNeighbours {
        /// Opaque face id.
        face_id: String,
        /// Most hits wanted.
        maximum_results: u32,
    },
    /// Deletes face vectors by opaque face id; unknown ids are ignored (task 0427).
    FaceDelete {
        /// Opaque face ids.
        face_ids: Vec<String>,
    },
    /// Reports what the worker can do and what it stores.
    Status,
}

/// A face found in a photo: its opaque id and box, normalised to the image (task 0427).
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedFaceBox {
    /// Opaque face id.
    pub face_id: String,
    /// Left edge, 0..=1.
    pub x: f32,
    /// Top edge, 0..=1.
    pub y: f32,
    /// Width, 0..=1.
    pub width: f32,
    /// Height, 0..=1.
    pub height: f32,
    /// Detector confidence.
    pub score: f32,
}

/// One photo's similarity to each label of a [`PhotoVectorOperation::LabelScores`] request.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoLabelScoreRow {
    /// Opaque photo id.
    pub photo_id: String,
    /// Cosine similarity per label, in the request's order.
    pub scores: Vec<f32>,
}

/// The clustering of a [`PhotoVectorOperation::Cluster`] request.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhotoClusterOutcome {
    /// `(photo id, 0-based cluster index)` per photo that has a stored vector.
    pub assignments: Vec<(String, u32)>,
    /// 2D map position in `[-1, 1]` per assignment, in the same order.
    pub coordinates: Vec<(f32, f32)>,
    /// Vector id of each cluster's representative, indexed by cluster.
    pub representatives: Vec<String>,
}

/// One photo found by a text query.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoVectorHit {
    /// Opaque photo id.
    pub photo_id: String,
    /// Cosine similarity.
    pub score: f64,
}

/// What the worker stores for photos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoVectorStatus {
    /// Identity of the embedding model of the stored vectors.
    pub model: String,
    /// Vector dimensions.
    pub dimensions: u32,
    /// Vectors stored in the scope.
    pub stored: u64,
    /// Schema version of the photos collection (separate from the document collection's).
    pub collection_schema_version: u32,
    /// Whether the library embeds images (text vectors work on every library).
    pub images: bool,
    /// Whether the worker has the faces component loaded (task 0427).
    pub faces: bool,
}

/// The result of a [`PhotoVectorOperation`].
#[derive(Debug, Clone, PartialEq)]
pub enum PhotoVectorOutcome {
    /// The vector is stored.
    Embedded,
    /// Vectors removed.
    Deleted {
        /// How many of the ids were stored.
        removed: u32,
    },
    /// Nearest photos, best first.
    Hits(Vec<PhotoVectorHit>),
    /// Label scores per photo that has a stored vector.
    LabelScores(Vec<PhotoLabelScoreRow>),
    /// The clusters of the requested photos.
    Clusters(PhotoClusterOutcome),
    /// Faces found in one image (task 0427).
    Faces(Vec<DetectedFaceBox>),
    /// Worker status.
    Status(PhotoVectorStatus),
}

/// Provider-neutral semantic operations available to application hosts.
#[async_trait]
pub trait SemanticCapability: Send + Sync {
    /// Queries the local model identity or embeds a bounded batch without using the index.
    async fn text_embeddings(
        &self,
        _inputs: &[String],
        _query: bool,
        _expected_model: &str,
    ) -> Result<(String, Vec<Vec<f32>>), SemanticError> {
        Err(SemanticError::Unavailable)
    }

    /// Runs one photo-vector operation. Only a library whose model embeds images (an
    /// EmbeddingGemma 2 library with images enabled) provides it; every other capability
    /// reports [`SemanticError::Unavailable`].
    async fn photo_vectors(
        &self,
        _scope: &SemanticScope,
        _operation: PhotoVectorOperation,
    ) -> Result<PhotoVectorOutcome, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    /// Reports current capability health.
    async fn health(&self) -> Result<SemanticHealth, SemanticError>;

    /// Streams one provider-neutral document into the semantic capability.
    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError>;

    /// Streams an already-authorized PDF snapshot; unsupported capabilities reject it.
    async fn ingest_pdf_stream(
        &self,
        _ingestion: PdfStreamIngestion<'_>,
    ) -> Result<SemanticJobId, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    /// Maximum PDF source length that this capability can actually ingest.
    async fn max_pdf_source_bytes(&self) -> Result<u64, SemanticError> {
        Ok(MAX_STREAM_BYTES)
    }

    /// Executes a tenant/library-scoped semantic query.
    async fn query(&self, query: SemanticQuery)
    -> Result<Vec<SemanticSearchResult>, SemanticError>;

    /// Reads one ingestion job inside its tenant/library scope.
    async fn ingestion_job(
        &self,
        scope: SemanticScope,
        job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError>;

    /// Reads a finite snapshot of events inside a tenant/library scope.
    async fn events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError>;

    /// Executes one bounded hybrid knowledge retrieval.
    ///
    /// Capabilities that have no knowledge route report themselves unavailable
    /// rather than silently degrading search into a dense-only query.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, capability, or protocol failure.
    async fn knowledge_search(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::knowledge_retrieval::KnowledgeRetrievalRequest,
    ) -> Result<fm_semantic_worker::knowledge_retrieval::KnowledgeRetrieval, SemanticError> {
        let _ = (request_id, request);
        Err(SemanticError::Unavailable)
    }

    /// Reports full-text and query-embedding availability independently.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, capability, or protocol failure.
    async fn knowledge_capabilities(
        &self,
    ) -> Result<fm_semantic_worker::knowledge_retrieval::KnowledgeCapabilities, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    /// Whether this capability can accept example-aware, kind/text-aware multi-vector labelling.
    /// In-process capabilities already use that API; IPC implementations override this
    /// with the negotiated worker capability.
    async fn supports_multi_vector_labelling(&self) -> Result<bool, SemanticError> {
        Ok(true)
    }

    /// Whether this capability accepts hidden/exact lexical labels. Lexical support is opt-in;
    /// existing in-process capabilities must explicitly opt in rather than having labels dropped.
    async fn supports_lexical_labelling(&self) -> Result<bool, SemanticError> {
        Ok(false)
    }

    /// Executes one corpus-theme operation over indexed chunk embeddings.
    ///
    /// Capabilities without a theme route report themselves unavailable.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, capability, or protocol failure.
    async fn corpus_themes(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::corpus_theme_ipc::ThemeRequest,
    ) -> Result<fm_semantic_worker::corpus_theme_ipc::ThemeResponse, SemanticError> {
        let _ = (request_id, request);
        Err(SemanticError::Unavailable)
    }

    /// Executes one corpus-theme operation and forwards live `(done, total)`
    /// progress. The default delegates to `corpus_themes` and drops only the
    /// callback, so existing implementations need no changes.
    async fn corpus_themes_with_progress(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::corpus_theme_ipc::ThemeRequest,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<fm_semantic_worker::corpus_theme_ipc::ThemeResponse, SemanticError> {
        let _ = progress;
        self.corpus_themes(request_id, request).await
    }

    /// Requests cancellation of an opaque operation.
    async fn cancel(&self, operation_id: SemanticOperationId) -> Result<bool, SemanticError>;

    /// Requests a bounded graceful shutdown.
    async fn shutdown(&self, grace: Duration) -> Result<(), SemanticError>;

    /// Stops any worker that is currently serving and drops the cached
    /// connection so the next operation starts a freshly configured one.
    ///
    /// Hosts call this after the backend-authoritative active model changed:
    /// the running worker still holds the previous model and its index. A
    /// capability with no separate worker process is unaffected.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or protocol failure. A capability that is
    /// simply not running reports success.
    async fn restart(&self, grace: Duration) -> Result<(), SemanticError> {
        let _ = grace;
        Ok(())
    }
}

struct UnavailableSemanticCapability;

#[async_trait]
impl SemanticCapability for UnavailableSemanticCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    async fn ingest(&self, _ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    async fn query(
        &self,
        _query: SemanticQuery,
    ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    async fn ingestion_job(
        &self,
        _scope: SemanticScope,
        _job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    async fn events(
        &self,
        _scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    async fn cancel(&self, _operation_id: SemanticOperationId) -> Result<bool, SemanticError> {
        Err(SemanticError::Unavailable)
    }

    async fn shutdown(&self, _grace: Duration) -> Result<(), SemanticError> {
        Err(SemanticError::Unavailable)
    }
}

#[derive(Clone)]
struct FakeDocument {
    metadata: BTreeMap<String, String>,
    content: Vec<u8>,
}

/// Deterministic in-memory semantic capability for mock mode and tests.
#[derive(Default)]
pub struct FakeSemanticCapability {
    photos: Mutex<FakePhotos>,
    documents: Mutex<BTreeMap<(SemanticScope, DocumentId), FakeDocument>>,
    jobs: Mutex<BTreeMap<(SemanticScope, SemanticJobId), SemanticIngestionJob>>,
    next_job_id: AtomicU64,
    draining: AtomicBool,
}

/// Turns "image" bytes into a label whose words the fake embeds like query text.
pub type FakePhotoLabeler = Arc<dyn Fn(&[u8]) -> String + Send + Sync>;

#[derive(Default)]
struct FakePhotos {
    /// `Some` once photo vectors are enabled: the fake then behaves like a Gemma library.
    labeler: Option<FakePhotoLabeler>,
    vectors: BTreeMap<(SemanticScope, String), Vec<f32>>,
    embed_calls: u64,
    text_embed_calls: u64,
}

/// Words the fake embedding space distinguishes.
const FAKE_VOCABULARY: [&str; 8] = ["red", "green", "blue", "grey", "cat", "dog", "beach", "car"];

/// Deterministic shared text/image embedding of the fake: a bag of vocabulary words, plus one
/// "other" dimension that is set when the text holds none of them, so unrelated texts are not
/// close to each other.
fn fake_embedding(text: &str) -> Vec<f32> {
    let lowered = text.to_lowercase();
    let present: Vec<bool> = FAKE_VOCABULARY
        .iter()
        .map(|word| lowered.contains(word))
        .collect();
    let any = present.iter().any(|found| *found);
    let mut vector: Vec<f32> = present
        .iter()
        .map(|found| if *found { 1.0 } else { 0.01 })
        .collect();
    vector.push(if any { 0.01 } else { 1.0 });
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    for value in &mut vector {
        *value /= norm;
    }
    vector
}

fn fake_cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl FakeSemanticCapability {
    /// Creates an empty deterministic capability.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the fake behave like a Gemma library with images: `labeler` describes an image in
    /// words, which the fake embeds into the same space as query text. Without this the fake
    /// reports photo vectors as unavailable, like an E5 library.
    #[must_use]
    pub fn with_photo_vectors(self, labeler: FakePhotoLabeler) -> Self {
        self.photos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .labeler = Some(labeler);
        self
    }

    /// How many images were embedded (not counting replaced duplicates' deletion).
    #[must_use]
    pub fn photo_embed_calls(&self) -> u64 {
        self.photos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .embed_calls
    }

    /// How many caption texts were embedded.
    #[must_use]
    pub fn photo_text_embed_calls(&self) -> u64 {
        self.photos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .text_embed_calls
    }

    /// Photo ids stored in `scope`, sorted.
    #[must_use]
    pub fn stored_photo_ids(&self, scope: &SemanticScope) -> Vec<String> {
        self.photos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .vectors
            .keys()
            .filter(|(stored_scope, _)| stored_scope == scope)
            .map(|(_, id)| id.clone())
            .collect()
    }
}

#[async_trait]
impl SemanticCapability for FakeSemanticCapability {
    async fn photo_vectors(
        &self,
        scope: &SemanticScope,
        operation: PhotoVectorOperation,
    ) -> Result<PhotoVectorOutcome, SemanticError> {
        let mut photos = self
            .photos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let labeler = photos.labeler.clone();
        match operation {
            PhotoVectorOperation::Embed {
                photo_id, content, ..
            } => {
                let Some(labeler) = labeler else {
                    return Err(SemanticError::Unavailable);
                };
                photos.embed_calls += 1;
                photos.vectors.insert(
                    (scope.clone(), photo_id),
                    fake_embedding(&labeler(&content)),
                );
                Ok(PhotoVectorOutcome::Embedded)
            }
            PhotoVectorOperation::EmbedText { photo_id, text } => {
                photos.text_embed_calls += 1;
                photos
                    .vectors
                    .insert((scope.clone(), photo_id), fake_embedding(&text));
                Ok(PhotoVectorOutcome::Embedded)
            }
            PhotoVectorOperation::Delete { photo_ids } => {
                let removed = photo_ids
                    .into_iter()
                    .filter(|id| {
                        photos
                            .vectors
                            .remove(&(scope.clone(), id.clone()))
                            .is_some()
                    })
                    .count();
                Ok(PhotoVectorOutcome::Deleted {
                    removed: u32::try_from(removed).unwrap_or(u32::MAX),
                })
            }
            PhotoVectorOperation::Search {
                query,
                maximum_results,
            } => {
                let needle = fake_embedding(&query);
                let mut hits: Vec<PhotoVectorHit> = photos
                    .vectors
                    .iter()
                    .filter(|((stored_scope, _), _)| stored_scope == scope)
                    .map(|((_, id), vector)| PhotoVectorHit {
                        photo_id: id.clone(),
                        score: f64::from(
                            vector.iter().zip(&needle).map(|(a, b)| a * b).sum::<f32>(),
                        ),
                    })
                    .collect();
                hits.sort_by(|a, b| {
                    b.score
                        .total_cmp(&a.score)
                        .then_with(|| a.photo_id.cmp(&b.photo_id))
                });
                hits.truncate(usize::try_from(maximum_results).unwrap_or(usize::MAX));
                Ok(PhotoVectorOutcome::Hits(hits))
            }
            PhotoVectorOperation::Neighbours {
                photo_id,
                maximum_results,
            } => {
                let Some(source) = photos.vectors.get(&(scope.clone(), photo_id.clone())) else {
                    return Ok(PhotoVectorOutcome::Hits(Vec::new()));
                };
                let mut hits: Vec<PhotoVectorHit> = photos
                    .vectors
                    .iter()
                    .filter(|((stored_scope, id), _)| stored_scope == scope && *id != photo_id)
                    .map(|((_, id), vector)| PhotoVectorHit {
                        photo_id: id.clone(),
                        score: f64::from(fake_cosine(vector, source)),
                    })
                    .collect();
                hits.sort_by(|a, b| {
                    b.score
                        .total_cmp(&a.score)
                        .then_with(|| a.photo_id.cmp(&b.photo_id))
                });
                hits.truncate(usize::try_from(maximum_results).unwrap_or(usize::MAX));
                Ok(PhotoVectorOutcome::Hits(hits))
            }
            PhotoVectorOperation::LabelScores { photo_ids, labels } => {
                if labels.is_empty() {
                    return Err(SemanticError::InvalidRequest(
                        "labels out of range".to_owned(),
                    ));
                }
                let label_vectors: Vec<Vec<f32>> =
                    labels.iter().map(|label| fake_embedding(label)).collect();
                let rows = photo_ids
                    .into_iter()
                    .filter_map(|id| {
                        let vector = photos.vectors.get(&(scope.clone(), id.clone()))?;
                        Some(PhotoLabelScoreRow {
                            photo_id: id,
                            scores: label_vectors
                                .iter()
                                .map(|label| fake_cosine(vector, label))
                                .collect(),
                        })
                    })
                    .collect();
                Ok(PhotoVectorOutcome::LabelScores(rows))
            }
            PhotoVectorOperation::Cluster {
                photo_ids,
                max_clusters,
                ..
            } => {
                // Deterministic: stored photos, in request order, dealt round-robin into
                // `max_clusters` (at most photos / 2, at least one) clusters; the first member
                // of each cluster represents it.
                let stored: Vec<String> = photo_ids
                    .into_iter()
                    .filter(|id| photos.vectors.contains_key(&(scope.clone(), id.clone())))
                    .collect();
                let clusters = usize::try_from(max_clusters)
                    .unwrap_or(usize::MAX)
                    .min(stored.len() / 2)
                    .max(1)
                    .min(stored.len());
                Ok(PhotoVectorOutcome::Clusters(PhotoClusterOutcome {
                    representatives: stored.iter().take(clusters).cloned().collect(),
                    coordinates: (0..stored.len())
                        .map(|index| {
                            let angle = index as f32;
                            (angle.cos(), angle.sin())
                        })
                        .collect(),
                    assignments: stored
                        .into_iter()
                        .enumerate()
                        .map(|(index, id)| {
                            (id, u32::try_from(index % clusters).unwrap_or(u32::MAX))
                        })
                        .collect(),
                }))
            }
            PhotoVectorOperation::FaceDetect { .. }
            | PhotoVectorOperation::FaceNeighbours { .. }
            | PhotoVectorOperation::FaceDelete { .. } => Err(SemanticError::Unavailable),
            PhotoVectorOperation::Status => Ok(PhotoVectorOutcome::Status(PhotoVectorStatus {
                model: "fake-gemma".to_owned(),
                dimensions: u32::try_from(FAKE_VOCABULARY.len() + 1).unwrap_or(u32::MAX),
                stored: photos
                    .vectors
                    .keys()
                    .filter(|(stored_scope, _)| stored_scope == scope)
                    .count() as u64,
                collection_schema_version: 1,
                images: labeler.is_some(),
                faces: false,
            })),
        }
    }

    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        if self.draining.load(Ordering::Relaxed) {
            Ok(SemanticHealth::Draining)
        } else {
            Ok(SemanticHealth::Serving)
        }
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        if self.draining.load(Ordering::Relaxed) {
            return Err(SemanticError::Unavailable);
        }
        let id = self.next_job_id.fetch_add(1, Ordering::Relaxed) + 1;
        let job_id = SemanticJobId::new(format!("fake-job-{id}"));
        let scope = ingestion.scope;
        let document_id = ingestion.document_id;
        if ingestion
            .metadata
            .get(fm_semantic_protocol::STAT_PROBE_METADATA_KEY)
            .is_some_and(|value| value == "1")
        {
            // A probe stores nothing: it is unchanged when the stored copy has the same stamp.
            let unchanged = self
                .documents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&(scope.clone(), document_id.clone()))
                .is_some_and(|document| {
                    document
                        .metadata
                        .get(fm_semantic_protocol::STAT_STAMP_METADATA_KEY)
                        == ingestion
                            .metadata
                            .get(fm_semantic_protocol::STAT_STAMP_METADATA_KEY)
                });
            self.jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(
                    (scope, job_id.clone()),
                    SemanticIngestionJob {
                        job_id: job_id.clone(),
                        document_id,
                        state: if unchanged {
                            SemanticIngestionState::Completed
                        } else {
                            SemanticIngestionState::Skipped
                        },
                        completed_units: 1,
                        invalid_facet_counts: BTreeMap::new(),
                        detail: Some(
                            if unchanged {
                                fm_semantic_protocol::STAT_UNCHANGED_DETAIL
                            } else {
                                fm_semantic_protocol::STAT_CHANGED_DETAIL
                            }
                            .to_owned(),
                        ),
                    },
                );
            return Ok(job_id);
        }
        self.documents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                (scope.clone(), document_id.clone()),
                FakeDocument {
                    metadata: ingestion.metadata,
                    content: ingestion.content,
                },
            );
        self.jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                (scope, job_id.clone()),
                SemanticIngestionJob {
                    job_id: job_id.clone(),
                    document_id,
                    state: SemanticIngestionState::Completed,
                    completed_units: 1,
                    invalid_facet_counts: BTreeMap::new(),
                    detail: None,
                },
            );
        Ok(job_id)
    }

    async fn ingest_pdf_stream(
        &self,
        ingestion: PdfStreamIngestion<'_>,
    ) -> Result<SemanticJobId, SemanticError> {
        if ingestion.content_bytes > MAX_PDF_INGESTION_BYTES {
            return Err(SemanticError::LimitExceeded(
                "PDF source exceeds the client ceiling".into(),
            ));
        }
        let mut content = Vec::new();
        ingestion
            .reader
            .take(ingestion.content_bytes + 1)
            .read_to_end(&mut content)
            .await
            .map_err(|error| SemanticError::WorkerFailure(error.to_string()))?;
        if content.len() as u64 != ingestion.content_bytes
            || Sha256::digest(&content).as_slice() != ingestion.content_sha256
        {
            return Err(SemanticError::InvalidRequest(
                "PDF source length or checksum changed".into(),
            ));
        }
        self.ingest(DocumentIngestion {
            scope: ingestion.scope,
            operation_id: ingestion.operation_id,
            document_id: ingestion.document_id,
            metadata: ingestion.metadata,
            media_type: "application/pdf".into(),
            pdf_images_consented: ingestion.pdf_images_consented,
            content,
        })
        .await
    }

    async fn max_pdf_source_bytes(&self) -> Result<u64, SemanticError> {
        Ok(MAX_PDF_INGESTION_BYTES)
    }

    async fn query(
        &self,
        query: SemanticQuery,
    ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
        if self.draining.load(Ordering::Relaxed) {
            return Err(SemanticError::Unavailable);
        }
        let needle = query.text.to_lowercase();
        let limit = usize::try_from(query.maximum_results).unwrap_or(usize::MAX);
        Ok(self
            .documents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|((scope, _), _)| *scope == query.scope)
            .filter(|(_, document)| {
                query.concept.as_ref().is_none_or(|concept| {
                    document.metadata.get("concept_uri").is_some_and(|uri| {
                        concept
                            .concept_uris
                            .iter()
                            .any(|candidate| candidate == uri)
                    })
                })
            })
            .filter(|(_, document)| {
                String::from_utf8_lossy(&document.content)
                    .to_lowercase()
                    .contains(&needle)
            })
            .take(limit)
            .map(|((_, document_id), document)| SemanticSearchResult {
                document_id: document_id.clone(),
                score: 1.0,
                metadata: document.metadata.clone(),
                excerpt: String::from_utf8_lossy(&document.content)
                    .chars()
                    .take(256)
                    .collect(),
            })
            .collect())
    }

    async fn ingestion_job(
        &self,
        scope: SemanticScope,
        job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError> {
        self.jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(scope, job_id))
            .cloned()
            .ok_or_else(|| SemanticError::InvalidRequest("ingestion job was not found".to_owned()))
    }

    async fn events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        Ok(self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|((job_scope, _), _)| *job_scope == scope)
            .map(|((_, job_id), _)| SemanticProgressEvent {
                operation_id: SemanticOperationId::new(job_id.as_str()),
                phase: "completed".to_owned(),
            })
            .collect())
    }

    async fn cancel(&self, _operation_id: SemanticOperationId) -> Result<bool, SemanticError> {
        Ok(false)
    }

    async fn shutdown(&self, _grace: Duration) -> Result<(), SemanticError> {
        self.draining.store(true, Ordering::Relaxed);
        Ok(())
    }

    async fn restart(&self, grace: Duration) -> Result<(), SemanticError> {
        self.shutdown(grace).await
    }
}

/// Lazy IPC-backed semantic capability.
///
/// Construction only records connection configuration. The first semantic
/// operation connects to, or for desktop mode starts, the worker.
pub struct IpcSemanticCapability {
    connector: WorkerConnector,
    client: AsyncMutex<Option<WorkerClient>>,
}

impl IpcSemanticCapability {
    /// Configures an administrator-provisioned endpoint and secret.
    #[must_use]
    pub fn administrator_provisioned(
        endpoint: SemanticWorkerEndpoint,
        secret: SemanticWorkerSecret,
    ) -> Self {
        Self {
            connector: WorkerConnector::provisioned(endpoint, secret),
            client: AsyncMutex::new(None),
        }
    }

    /// Joins the desktop host's already-running worker without ever
    /// launching, replacing, or stopping it.
    ///
    /// Used by a separate process, such as an operator-attached `fm-server`,
    /// that reads the desktop's library on the same device. Shutdown and
    /// restart only drop this process's connection.
    #[must_use]
    pub fn desktop_attached(runtime_directory: &Path) -> Self {
        Self {
            connector: WorkerConnector::attached(runtime_directory),
            client: AsyncMutex::new(None),
        }
    }

    /// Configures a desktop worker that is discovered or launched on demand.
    #[must_use]
    pub fn desktop_on_demand(runtime_directory: &Path, executable: &Path) -> Self {
        Self {
            connector: WorkerConnector::desktop(runtime_directory, executable),
            client: AsyncMutex::new(None),
        }
    }

    /// Configures a production desktop worker resolved lazily from verified managed state.
    #[must_use]
    pub fn desktop_managed(
        runtime_directory: &Path,
        resolver: fm_semantic_worker::ManagedWorkerResolver,
    ) -> Self {
        Self {
            connector: WorkerConnector::desktop_managed_resolved(runtime_directory, resolver),
            client: AsyncMutex::new(None),
        }
    }

    /// Configures an explicitly non-production desktop worker bundle.
    ///
    /// All paths are resolved by the trusted desktop host from verified,
    /// catalog-installed artifacts; none originate in frontend requests.
    #[must_use]
    pub fn desktop_developer_bundle(
        runtime_directory: &Path,
        executable: &Path,
        data_directory: &Path,
        native_library_directory: &Path,
        model_pack: Option<fm_semantic_worker::DeveloperModelPackResolver>,
        original_model: Option<fm_semantic_worker::DeveloperManagedWorkerResolver>,
        ocr: fm_semantic_worker::DeveloperOcrResolvers,
    ) -> Self {
        let connector = WorkerConnector::desktop_developer(
            runtime_directory,
            executable,
            data_directory,
            Some(native_library_directory),
        );
        let connector = connector
            .with_developer_ocr_executable_resolver(ocr.executable)
            .with_developer_ocr_retention_resolver(ocr.retention);
        let connector = match model_pack {
            Some(resolver) => connector.with_developer_model_pack_resolver(resolver),
            None => connector,
        };
        Self {
            connector: match original_model {
                Some(resolver) => connector.with_developer_managed_worker_resolver(resolver),
                None => connector,
            },
            client: AsyncMutex::new(None),
        }
    }

    async fn worker_client(&self) -> Result<WorkerClient, SemanticError> {
        let mut client = self.client.lock().await;
        if let Some(client) = client.as_ref()
            && !client.session_is_expired()
        {
            return Ok(client.clone());
        }
        client.take();
        let connected = self
            .connector
            .connect()
            .await
            .map_err(SemanticError::from)?;
        *client = Some(connected.clone());
        Ok(connected)
    }

    async fn adapt_result<T>(
        &self,
        result: Result<T, fm_semantic_worker::ClientError>,
    ) -> Result<T, SemanticError> {
        if result.as_ref().is_err_and(connection_is_unusable) {
            self.client.lock().await.take();
        }
        result.map_err(SemanticError::from)
    }
}

#[async_trait]
impl SemanticCapability for IpcSemanticCapability {
    async fn photo_vectors(
        &self,
        scope: &SemanticScope,
        operation: PhotoVectorOperation,
    ) -> Result<PhotoVectorOutcome, SemanticError> {
        use fm_semantic_protocol::v1::photo_vector_request::Operation;
        use fm_semantic_protocol::v1::photo_vector_response::Result as Outcome;
        let operation = match operation {
            PhotoVectorOperation::Embed {
                photo_id,
                media_type,
                content,
                modified_at_ms,
            } => Operation::Embed(fm_semantic_protocol::v1::PhotoEmbed {
                photo_id,
                media_type,
                content,
                modified_at_ms,
            }),
            PhotoVectorOperation::EmbedText { photo_id, text } => {
                Operation::TextEmbed(fm_semantic_protocol::v1::PhotoTextEmbed { photo_id, text })
            }
            PhotoVectorOperation::Delete { photo_ids } => {
                Operation::Delete(fm_semantic_protocol::v1::PhotoDelete { photo_ids })
            }
            PhotoVectorOperation::Search {
                query,
                maximum_results,
            } => Operation::Search(fm_semantic_protocol::v1::PhotoSearch {
                query,
                maximum_results,
            }),
            PhotoVectorOperation::Neighbours {
                photo_id,
                maximum_results,
            } => Operation::Neighbours(fm_semantic_protocol::v1::PhotoNeighbours {
                photo_id,
                maximum_results,
            }),
            PhotoVectorOperation::LabelScores { photo_ids, labels } => {
                Operation::LabelScores(fm_semantic_protocol::v1::PhotoLabelScores {
                    photo_ids,
                    labels,
                })
            }
            PhotoVectorOperation::Cluster {
                photo_ids,
                min_clusters,
                max_clusters,
                max_iterations,
                seed,
                image_weight,
                extra_features,
            } => {
                Operation::Cluster(fm_semantic_protocol::v1::PhotoCluster {
                    photo_ids,
                    min_clusters,
                    max_clusters,
                    max_iterations,
                    seed,
                    image_weight,
                    extra_features: extra_features
                        .into_iter()
                        .map(|(photo_id, values)| {
                            fm_semantic_protocol::v1::PhotoClusterFeatureRow { photo_id, values }
                        })
                        .collect(),
                })
            }
            PhotoVectorOperation::FaceDetect {
                photo_id,
                content,
                previous_faces,
            } => Operation::FaceDetect(fm_semantic_protocol::v1::FaceDetect {
                photo_id,
                media_type: "image/jpeg".to_owned(),
                content,
                previous_faces,
            }),
            PhotoVectorOperation::FaceNeighbours {
                face_id,
                maximum_results,
            } => Operation::FaceNeighbours(fm_semantic_protocol::v1::FaceNeighbours {
                face_id,
                maximum_results,
            }),
            PhotoVectorOperation::FaceDelete { face_ids } => {
                Operation::FaceDelete(fm_semantic_protocol::v1::FaceDelete { face_ids })
            }
            PhotoVectorOperation::Status => {
                Operation::Status(fm_semantic_protocol::v1::PhotoStatusQuery {})
            }
        };
        let client = self.worker_client().await?;
        let outcome = self
            .adapt_result(
                client
                    .photo_vectors(
                        fm_semantic_worker::IngestionScope::new(
                            scope.tenant_id.as_str(),
                            scope.library_id.as_str(),
                        ),
                        operation,
                    )
                    .await,
            )
            .await?;
        Ok(match outcome {
            Outcome::Embedded(_) => PhotoVectorOutcome::Embedded,
            Outcome::Deleted(deleted) => PhotoVectorOutcome::Deleted {
                removed: deleted.removed,
            },
            Outcome::Results(results) => PhotoVectorOutcome::Hits(
                results
                    .hits
                    .into_iter()
                    .map(|hit| PhotoVectorHit {
                        photo_id: hit.photo_id,
                        score: hit.score,
                    })
                    .collect(),
            ),
            Outcome::LabelScores(results) => PhotoVectorOutcome::LabelScores(
                results
                    .rows
                    .into_iter()
                    .map(|row| PhotoLabelScoreRow {
                        photo_id: row.photo_id,
                        scores: row.scores,
                    })
                    .collect(),
            ),
            Outcome::Clusters(results) => PhotoVectorOutcome::Clusters(PhotoClusterOutcome {
                coordinates: results
                    .assignments
                    .iter()
                    .map(|row| (row.x, row.y))
                    .collect(),
                assignments: results
                    .assignments
                    .into_iter()
                    .map(|row| (row.photo_id, row.cluster))
                    .collect(),
                representatives: results.representatives,
            }),
            Outcome::Status(status) => PhotoVectorOutcome::Status(PhotoVectorStatus {
                model: status.model,
                dimensions: status.dimensions,
                stored: status.stored,
                collection_schema_version: status.collection_schema_version,
                images: status.images,
                faces: status.faces,
            }),
            Outcome::FaceDetections(detections) => PhotoVectorOutcome::Faces(
                detections
                    .faces
                    .into_iter()
                    .map(|face| DetectedFaceBox {
                        face_id: face.face_id,
                        x: face.x,
                        y: face.y,
                        width: face.width,
                        height: face.height,
                        score: face.score,
                    })
                    .collect(),
            ),
        })
    }

    async fn text_embeddings(
        &self,
        inputs: &[String],
        query: bool,
        expected_model: &str,
    ) -> Result<(String, Vec<Vec<f32>>), SemanticError> {
        let client = self.worker_client().await?;
        self.adapt_result(client.text_embeddings(inputs, query, expected_model).await)
            .await
    }

    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        let client = self.worker_client().await?;
        match self.adapt_result(client.health().await).await? {
            fm_semantic_worker::WorkerHealth::Serving => Ok(SemanticHealth::Serving),
            fm_semantic_worker::WorkerHealth::Degraded => Ok(SemanticHealth::Degraded),
            fm_semantic_worker::WorkerHealth::Draining => Ok(SemanticHealth::Draining),
        }
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        let DocumentIngestion {
            scope,
            operation_id,
            document_id,
            metadata,
            media_type,
            pdf_images_consented,
            content,
        } = ingestion;
        let client = self.worker_client().await?;
        self.adapt_result(
            client
                .ingest_with_pdf_images(
                    operation_id.as_str(),
                    fm_semantic_worker::IngestionScope::new(
                        scope.tenant_id.as_str(),
                        scope.library_id.as_str(),
                    ),
                    document_id.as_str(),
                    metadata,
                    fm_semantic_worker::IngestionMedia {
                        media_type: &media_type,
                        pdf_images_consented,
                    },
                    content,
                )
                .await,
        )
        .await
        .map(SemanticJobId::new)
    }

    async fn ingest_pdf_stream(
        &self,
        ingestion: PdfStreamIngestion<'_>,
    ) -> Result<SemanticJobId, SemanticError> {
        let client = self.worker_client().await?;
        self.adapt_result(
            client
                .ingest_pdf_reader(
                    ingestion.operation_id.as_str(),
                    fm_semantic_worker::IngestionScope::new(
                        ingestion.scope.tenant_id.as_str(),
                        ingestion.scope.library_id.as_str(),
                    ),
                    ingestion.document_id.as_str(),
                    ingestion.metadata,
                    ingestion.pdf_images_consented,
                    ingestion.reader,
                    ingestion.content_bytes,
                    ingestion.content_sha256,
                )
                .await,
        )
        .await
        .map(SemanticJobId::new)
    }

    async fn max_pdf_source_bytes(&self) -> Result<u64, SemanticError> {
        Ok(self.worker_client().await?.max_pdf_ingestion_bytes())
    }

    async fn query(
        &self,
        query: SemanticQuery,
    ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
        let SemanticQuery {
            scope,
            request_id,
            text,
            concept,
            maximum_results,
        } = query;
        let client = self.worker_client().await?;
        let result = if let Some(concept) = concept {
            client
                .query_concepts_with_request_id(
                    request_id.as_str(),
                    scope.tenant_id.as_str(),
                    scope.library_id.as_str(),
                    fm_semantic_worker::ConceptFolderQuery {
                        vocabulary_id: concept.vocabulary_id,
                        concept_uris: concept.concept_uris,
                        root_id: concept.root_id,
                        workspace_id: concept.workspace_id,
                        include_unavailable: concept.include_unavailable,
                        offset: concept.offset,
                    },
                    maximum_results,
                )
                .await
        } else {
            client
                .query_with_request_id(
                    request_id.as_str(),
                    scope.tenant_id.as_str(),
                    scope.library_id.as_str(),
                    &text,
                    maximum_results,
                )
                .await
        };
        self.adapt_result(result).await.map(|results| {
            results
                .into_iter()
                .map(|result| SemanticSearchResult {
                    document_id: DocumentId::new(result.document_id),
                    score: result.score,
                    metadata: result.metadata,
                    excerpt: result.excerpt,
                })
                .collect()
        })
    }

    async fn knowledge_search(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::knowledge_retrieval::KnowledgeRetrievalRequest,
    ) -> Result<fm_semantic_worker::knowledge_retrieval::KnowledgeRetrieval, SemanticError> {
        let client = self.worker_client().await?;
        let result = client.knowledge_search(request_id.as_str(), &request).await;
        self.adapt_result(result).await
    }

    async fn knowledge_capabilities(
        &self,
    ) -> Result<fm_semantic_worker::knowledge_retrieval::KnowledgeCapabilities, SemanticError> {
        let client = self.worker_client().await?;
        let result = client.knowledge_capabilities().await;
        self.adapt_result(result).await
    }

    async fn supports_multi_vector_labelling(&self) -> Result<bool, SemanticError> {
        let client = self.worker_client().await?;
        Ok(
            client.supports(fm_semantic_protocol::v1::Capability::MultiVectorLabelling)
                && client.supports(fm_semantic_protocol::v1::Capability::TypedCorpusThemes)
                && client.supports(fm_semantic_protocol::v1::Capability::ExampleVectorLabelling),
        )
    }

    async fn supports_lexical_labelling(&self) -> Result<bool, SemanticError> {
        let client = self.worker_client().await?;
        Ok(client.supports(fm_semantic_protocol::v1::Capability::LexicalLabelling))
    }

    async fn corpus_themes(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::corpus_theme_ipc::ThemeRequest,
    ) -> Result<fm_semantic_worker::corpus_theme_ipc::ThemeResponse, SemanticError> {
        let client = self.worker_client().await?;
        let result = client.corpus_themes(request_id.as_str(), &request).await;
        self.adapt_result(result).await
    }

    async fn corpus_themes_with_progress(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::corpus_theme_ipc::ThemeRequest,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<fm_semantic_worker::corpus_theme_ipc::ThemeResponse, SemanticError> {
        let client = self.worker_client().await?;
        let result = client
            .corpus_themes_with_progress(request_id.as_str(), &request, progress)
            .await;
        self.adapt_result(result).await
    }

    async fn ingestion_job(
        &self,
        scope: SemanticScope,
        job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError> {
        let client = self.worker_client().await?;
        self.adapt_result(
            client
                .ingestion_job(
                    scope.tenant_id.as_str(),
                    scope.library_id.as_str(),
                    job_id.as_str(),
                )
                .await,
        )
        .await
        .map(|job| SemanticIngestionJob {
            job_id: SemanticJobId::new(job.job_id),
            document_id: DocumentId::new(job.document_id),
            state: match job.state {
                fm_semantic_worker::IngestionState::Pending => SemanticIngestionState::Pending,
                fm_semantic_worker::IngestionState::Running => SemanticIngestionState::Running,
                fm_semantic_worker::IngestionState::Completed => SemanticIngestionState::Completed,
                fm_semantic_worker::IngestionState::Failed => SemanticIngestionState::Failed,
                fm_semantic_worker::IngestionState::Cancelled => SemanticIngestionState::Cancelled,
                fm_semantic_worker::IngestionState::Skipped => SemanticIngestionState::Skipped,
            },
            completed_units: job.completed_units,
            detail: job.detail,
            invalid_facet_counts: job.invalid_facet_counts.into_iter().collect(),
        })
    }

    async fn events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        let client = self.worker_client().await?;
        self.adapt_result(
            client
                .events_snapshot(scope.tenant_id.as_str(), scope.library_id.as_str())
                .await,
        )
        .await
        .map(|events| {
            events
                .into_iter()
                .map(|event| SemanticProgressEvent {
                    operation_id: SemanticOperationId::new(event.operation_id),
                    phase: event.phase,
                })
                .collect()
        })
    }

    async fn cancel(&self, operation_id: SemanticOperationId) -> Result<bool, SemanticError> {
        let client = self.worker_client().await?;
        let result = client.cancel(operation_id.as_str()).await;
        self.adapt_result(result).await
    }

    async fn shutdown(&self, grace: Duration) -> Result<(), SemanticError> {
        if self.connector.is_attached() {
            self.client.lock().await.take();
            return Ok(());
        }
        let Some(client) = self.client.lock().await.as_ref().cloned() else {
            return Ok(());
        };
        let result = client.shutdown(grace).await;
        self.adapt_result(result).await
    }

    async fn restart(&self, grace: Duration) -> Result<(), SemanticError> {
        let mut cached = self.client.lock().await;
        if self.connector.is_attached() {
            cached.take();
            return Ok(());
        }
        // Taken before the shutdown round trip so the connection is dropped
        // even if the worker refuses or the transport fails: a stale client
        // pointing at the previous model must never be reused.
        let client = match cached.take() {
            Some(client) => Some(client),
            None => self
                .connector
                .connect_existing()
                .await
                .map_err(SemanticError::from)?,
        };
        let Some(client) = client else {
            return Ok(());
        };
        // A cached connection can outlive a worker that exited while the host
        // was idle. Confirm the process state even when its shutdown
        // round-trip fails; an already-absent worker is a successful restart.
        let _shutdown_result = client.shutdown(grace).await;
        drop(client);
        self.connector
            .wait_until_stopped(grace.saturating_add(Duration::from_secs(2)))
            .await
            .map_err(SemanticError::from)
    }
}

fn connection_is_unusable(error: &fm_semantic_worker::ClientError) -> bool {
    matches!(
        error,
        fm_semantic_worker::ClientError::Io(_)
            | fm_semantic_worker::ClientError::Frame(FrameError::Io(_) | FrameError::Decode(_))
            | fm_semantic_worker::ClientError::Unauthenticated
            | fm_semantic_worker::ClientError::Disconnected
            | fm_semantic_worker::ClientError::UnexpectedResponse
    )
}

/// Coordinates semantic operations without exposing worker transport details.
#[derive(Clone)]
pub struct SemanticService {
    capability: Arc<dyn SemanticCapability>,
    last_search: Arc<Mutex<Option<tokio::time::Instant>>>,
}

impl SemanticService {
    /// Creates a service over one semantic capability implementation.
    #[must_use]
    pub fn new(capability: Arc<dyn SemanticCapability>) -> Self {
        Self {
            capability,
            last_search: Arc::new(Mutex::new(None)),
        }
    }

    /// Marks user-facing search activity that should keep the worker resident.
    pub(crate) fn record_search_activity(&self) {
        *self
            .last_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tokio::time::Instant::now());
    }

    /// When user-facing search activity was last recorded.
    pub(crate) fn last_search_activity(&self) -> Option<tokio::time::Instant> {
        *self
            .last_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A service whose every call reports the capability as unavailable.
    pub fn unavailable() -> Self {
        Self::new(Arc::new(UnavailableSemanticCapability))
    }

    /// Whether example-aware multi-vector labelling is supported by this semantic capability.
    pub async fn supports_multi_vector_labelling(&self) -> Result<bool, SemanticError> {
        self.capability.supports_multi_vector_labelling().await
    }

    /// Whether lexical hidden/exact-alt labelling is explicitly supported.
    pub async fn supports_lexical_labelling(&self) -> Result<bool, SemanticError> {
        self.capability.supports_lexical_labelling().await
    }

    /// The text embedding model the worker currently serves.
    pub async fn text_embedding_model(&self) -> Result<String, SemanticError> {
        Ok(self.capability.text_embeddings(&[], false, "").await?.0)
    }

    /// Embeds `inputs` with the model the caller expects, as queries or as documents.
    pub async fn embed_text(
        &self,
        inputs: &[String],
        query: bool,
        expected_model: &str,
    ) -> Result<Vec<Vec<f32>>, SemanticError> {
        Ok(self
            .capability
            .text_embeddings(inputs, query, expected_model)
            .await?
            .1)
    }

    /// Runs one photo-vector operation in `scope` (see [`PhotoVectorOperation`]).
    ///
    /// # Errors
    ///
    /// [`SemanticError::Unavailable`] when the library cannot embed images (E5, or Gemma
    /// without image embeddings), otherwise the worker's typed failure.
    pub async fn photo_vectors(
        &self,
        scope: &SemanticScope,
        operation: PhotoVectorOperation,
    ) -> Result<PhotoVectorOutcome, SemanticError> {
        self.capability.photo_vectors(scope, operation).await
    }

    /// Reports the worker's health, starting it when it is not running.
    pub async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.capability.health().await
    }

    /// Starts ingesting one document and returns the job to follow.
    pub async fn ingest(
        &self,
        ingestion: DocumentIngestion,
    ) -> Result<SemanticJobId, SemanticError> {
        self.capability.ingest(ingestion).await
    }

    pub(crate) async fn ingest_pdf_stream(
        &self,
        ingestion: PdfStreamIngestion<'_>,
    ) -> Result<SemanticJobId, SemanticError> {
        self.capability.ingest_pdf_stream(ingestion).await
    }

    pub(crate) async fn max_pdf_source_bytes(&self) -> Result<u64, SemanticError> {
        self.capability.max_pdf_source_bytes().await
    }

    /// Runs a semantic search over the authorized scope.
    pub async fn query(
        &self,
        query: SemanticQuery,
    ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
        self.record_search_activity();
        self.capability.query(query).await
    }

    /// Retrieves knowledge evidence for one request.
    pub async fn knowledge_search(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::knowledge_retrieval::KnowledgeRetrievalRequest,
    ) -> Result<fm_semantic_worker::knowledge_retrieval::KnowledgeRetrieval, SemanticError> {
        self.record_search_activity();
        self.capability.knowledge_search(request_id, request).await
    }

    /// Reports which retrieval routes the worker supports.
    pub async fn knowledge_capabilities(
        &self,
    ) -> Result<fm_semantic_worker::knowledge_retrieval::KnowledgeCapabilities, SemanticError> {
        self.record_search_activity();
        self.capability.knowledge_capabilities().await
    }

    /// Runs a corpus-theme request against the worker.
    pub async fn corpus_themes(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::corpus_theme_ipc::ThemeRequest,
    ) -> Result<fm_semantic_worker::corpus_theme_ipc::ThemeResponse, SemanticError> {
        self.record_search_activity();
        self.capability.corpus_themes(request_id, request).await
    }

    /// Runs a corpus-theme request and forwards live worker progress to the
    /// caller. The default capability implementation delegates to the existing
    /// `corpus_themes` method, so non-IPC capabilities keep their behavior.
    pub async fn corpus_themes_with_progress(
        &self,
        request_id: SemanticOperationId,
        request: fm_semantic_worker::corpus_theme_ipc::ThemeRequest,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<fm_semantic_worker::corpus_theme_ipc::ThemeResponse, SemanticError> {
        self.record_search_activity();
        self.capability
            .corpus_themes_with_progress(request_id, request, progress)
            .await
    }

    /// Reads the state of an ingestion job.
    pub async fn ingestion_job(
        &self,
        scope: SemanticScope,
        job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError> {
        self.capability.ingestion_job(scope, job_id).await
    }

    /// Streams the worker's ingestion events.
    pub async fn events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        self.capability.events(scope).await
    }

    /// Cancels an in-flight worker operation.
    pub async fn cancel(&self, operation_id: SemanticOperationId) -> Result<bool, SemanticError> {
        self.capability.cancel(operation_id).await
    }

    /// Stops the worker, waiting up to `grace` for in-flight work.
    pub async fn shutdown(&self, grace: Duration) -> Result<(), SemanticError> {
        self.capability.shutdown(grace).await
    }

    /// Stops the worker and lets the next request start a fresh one.
    pub async fn restart(&self, grace: Duration) -> Result<(), SemanticError> {
        self.capability.restart(grace).await
    }
}
