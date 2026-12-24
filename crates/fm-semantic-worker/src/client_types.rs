use super::*;

pub(crate) fn spawn_child_reaper(mut child: std::process::Child) {
    let task = tokio::task::spawn_blocking(move || {
        let _wait_result = child.wait();
    });
    drop(task);
}

pub(crate) async fn discover_desktop_worker(
    endpoint: &Endpoint,
    secret_path: &Path,
) -> Result<Option<WorkerClient>, ClientError> {
    match read_secret_file(secret_path) {
        Ok(secret) => match WorkerClient::connect(endpoint, secret).await {
            Ok(client) => Ok(Some(client)),
            Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
            Err(error) => Err(error),
        },
        Err(ClientError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            match connect_local(endpoint).await {
                Ok(_) => Err(ClientError::InvalidSecretFile),
                Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
                Err(error) => Err(error),
            }
        }
        Err(ClientError::InvalidSecretFile) => match connect_local(endpoint).await {
            Ok(_) => Err(ClientError::InvalidSecretFile),
            Err(error) if endpoint_is_absent_or_stale(&error) => Ok(None),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    }
}

pub(crate) fn endpoint_is_absent_or_stale(error: &ClientError) -> bool {
    match error {
        ClientError::Io(error) | ClientError::Frame(FrameError::Io(error)) => {
            io_error_is_absent_or_stale(error)
        }
        ClientError::Disconnected => true,
        _ => false,
    }
}

pub(crate) fn io_error_is_absent_or_stale(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::AddrNotAvailable
            | io::ErrorKind::NotConnected
            | io::ErrorKind::BrokenPipe
    )
}

pub(crate) type BoxedIo = Box<dyn LocalIo>;

pub(crate) trait LocalIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T> LocalIo for T where T: AsyncRead + AsyncWrite + Unpin + Send {}

pub(crate) struct ConnectionWriter {
    pub(crate) transport: AsyncMutex<tokio::io::WriteHalf<BoxedIo>>,
    pub(crate) disconnected: CancellationToken,
}

pub(crate) struct ClientInner {
    pub(crate) writer: AsyncMutex<tokio::io::WriteHalf<BoxedIo>>,
    pub(crate) pending: Mutex<HashMap<u64, PendingResponse>>,
    pub(crate) next_id: AtomicU64,
    pub(crate) limits: RwLock<ProtocolLimits>,
    pub(crate) handles: AtomicUsize,
    pub(crate) close: CancellationToken,
}

#[derive(Clone)]
pub(crate) struct PendingResponse {
    pub(crate) sender: mpsc::Sender<v1::ServerFrame>,
    pub(crate) completed: Arc<AtomicBool>,
}

pub(crate) struct PendingRequest {
    pub(crate) inner: Arc<ClientInner>,
    pub(crate) correlation_id: u64,
    pub(crate) cancellation: Option<PendingCancellation>,
    pub(crate) completed: Arc<AtomicBool>,
}

pub(crate) struct PendingCancellation {
    pub(crate) session: v1::SessionContext,
    pub(crate) request_id: String,
}

impl PendingRequest {
    pub(crate) fn completed(&mut self) {
        self.completed.store(true, Ordering::Release);
        self.cancellation = None;
    }
}

impl Drop for PendingRequest {
    fn drop(&mut self) {
        self.inner
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.correlation_id);
        let Some(cancellation) = self.cancellation.take() else {
            return;
        };
        if self.completed.load(Ordering::Acquire) {
            return;
        }
        spawn_best_effort_cancellation(Arc::clone(&self.inner), cancellation);
    }
}

impl ClientInner {
    pub(crate) fn limits(&self) -> ProtocolLimits {
        *self
            .limits
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Reusable multiplexed client for one authenticated worker session.
pub struct WorkerClient {
    pub(crate) inner: Arc<ClientInner>,
    pub(crate) session: v1::SessionContext,
    pub(crate) session_expires_at: Option<tokio::time::Instant>,
    pub(crate) protocol_version: u32,
    pub(crate) capabilities: BTreeSet<v1::Capability>,
}

/// A host-facing semantic result detached from protobuf DTOs.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    /// Opaque document identifier.
    pub document_id: String,
    /// Deterministic fake relevance score.
    pub score: f64,
    /// Structured document metadata.
    pub metadata: BTreeMap<String, String>,
    /// Bounded matching excerpt.
    pub excerpt: String,
}

/// Stable concept-folder query carried over the authenticated worker channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptFolderQuery {
    /// Vocabulary owning the selected concepts.
    pub vocabulary_id: String,
    /// Pre-expanded stable concept URIs.
    pub concept_uris: Vec<String>,
    /// Optional enrolled-root scope.
    pub root_id: Option<String>,
    /// Optional workspace scope.
    pub workspace_id: Option<String>,
    /// Whether currently unavailable occurrences remain visible.
    pub include_unavailable: bool,
    /// Stable paging offset.
    pub offset: u64,
}

/// Tenant and library ownership for a host-provided ingestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionScope {
    pub(crate) tenant_id: String,
    pub(crate) library_id: String,
}

impl IngestionScope {
    /// Creates an opaque tenant/library scope.
    pub fn new(tenant_id: impl Into<String>, library_id: impl Into<String>) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            library_id: library_id.into(),
        }
    }
}

/// Host-facing ingestion status detached from protobuf DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionJobStatus {
    /// Opaque job identifier.
    pub job_id: String,
    /// Opaque document identifier.
    pub document_id: String,
    /// Current lifecycle state.
    pub state: IngestionState,
    /// Completed phase work units; zero when progress is not known.
    pub completed_units: u64,
    /// Failure, exclusion, or completed-job evidence-coverage detail.
    pub detail: Option<String>,
    /// Invalid JSON Lines facet values, grouped by key.
    pub invalid_facet_counts: Vec<(String, u64)>,
}

/// One validated, path-free ingestion request handed to a worker backend.
#[derive(Debug, Clone)]
pub struct WorkerIngestionInput {
    /// Stable request/job identity.
    pub job_id: String,
    /// Tenant boundary.
    pub tenant_id: String,
    /// Enrolled library.
    pub library_id: String,
    /// Opaque document identity.
    pub document_id: String,
    /// Trusted media type.
    pub media_type: String,
    /// Host-authorized consent for PDF image embeddings.
    pub pdf_images_consented: bool,
    /// Structured host metadata.
    pub metadata: BTreeMap<String, String>,
    /// Bounded source bytes.
    pub content: Vec<u8>,
    /// Isolated text conversion of a verified PDF spool, never accompanied by bytes.
    #[cfg(feature = "experimental-large-pdf")]
    pub pdf_text: Option<ingestion::PdfTextSource>,
}

/// Trusted media type and host-authorized PDF image choice for one ingestion.
#[derive(Debug, Clone, Copy)]
pub struct IngestionMedia<'a> {
    /// IANA media type.
    pub media_type: &'a str,
    /// Immutable library image choice for PDF content.
    pub pdf_images_consented: bool,
}

/// Durable worker-job snapshot returned through the protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerIngestionJob {
    /// Opaque document identity.
    pub document_id: String,
    /// Current lifecycle state.
    pub state: IngestionState,
    /// Stable detailed phase.
    pub phase: String,
    /// Completed work units.
    pub completed: u64,
    /// Total known work units.
    pub total: u64,
    /// Sanitized failure, if any.
    pub error: Option<String>,
    /// Non-fatal evidence-coverage omissions on completed jobs only.
    pub coverage_detail: Option<String>,
    /// Invalid JSON Lines facet values, grouped by key.
    pub invalid_facet_counts: Vec<(String, u64)>,
}

/// Injectable durable ingestion implementation used by the local IPC server.
pub trait WorkerIngestionBackend: Send + Sync {
    /// Durably queues path-free content and returns its stable job identity.
    fn enqueue(
        &self,
        input: WorkerIngestionInput,
        cancellation: CancellationToken,
    ) -> Result<String, String>;

    /// Reads a job only within its authenticated tenant/library scope.
    fn job(
        &self,
        tenant_id: &str,
        library_id: &str,
        job_id: &str,
    ) -> Result<Option<WorkerIngestionJob>, String>;
}

/// One path-free semantic query handed to the worker retrieval backend.
#[derive(Debug, Clone)]
pub struct WorkerQueryInput {
    /// Tenant boundary.
    pub tenant_id: String,
    /// Enrolled library.
    pub library_id: String,
    /// User query text.
    pub query: String,
    /// Model-owned text prompt role; legacy requests are search.
    pub intent: v1::QueryIntent,
    /// Stable concept-folder selection, when this is not a dense text query.
    pub concept_query: Option<ConceptFolderQuery>,
    /// Maximum file-primary results.
    pub maximum_results: u32,
}

/// Injectable dense retrieval implementation used by the local IPC server.
pub trait WorkerQueryBackend: Send + Sync {
    /// Executes one bounded, tenant-scoped query.
    fn query(
        &self,
        input: WorkerQueryInput,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchResult>, String>;
}

/// Injectable bounded knowledge retrieval used by the local IPC server.
///
/// The worker owns candidate retrieval and evidence materialization only. The
/// host keeps filesystem, consent, and planning authority and sends opaque
/// identifiers plus already-authorized filters.
pub trait WorkerKnowledgeBackend: Send + Sync {
    /// Reports full-text and query-embedding availability independently.
    fn capabilities(&self) -> knowledge_retrieval::KnowledgeCapabilities;

    /// Executes one bounded, tenant-scoped hybrid knowledge retrieval.
    ///
    /// # Errors
    ///
    /// Returns a typed capability, cancellation, or retrieval failure.
    fn search(
        &self,
        request: knowledge_retrieval::KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<knowledge_retrieval::KnowledgeRetrieval, knowledge_retrieval::KnowledgeRetrievalError>;
}

impl WorkerKnowledgeBackend for knowledge_retrieval::KnowledgeRetrievalService {
    fn capabilities(&self) -> knowledge_retrieval::KnowledgeCapabilities {
        Self::capabilities(self)
    }

    fn search(
        &self,
        request: knowledge_retrieval::KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<knowledge_retrieval::KnowledgeRetrieval, knowledge_retrieval::KnowledgeRetrievalError>
    {
        self.retrieve(request, cancellation)
    }
}

/// Host-facing ingestion lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestionState {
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

/// Host-facing worker health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerHealth {
    /// Ready for work.
    Serving,
    /// Alive but temporarily degraded.
    Degraded,
    /// Finishing active atomic work before exit.
    Draining,
}

/// Host-facing scoped progress event detached from protobuf DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerProgressEvent {
    /// Opaque job identifier.
    pub operation_id: String,
    /// Stable phase name.
    pub phase: String,
}

impl Clone for WorkerClient {
    fn clone(&self) -> Self {
        self.inner.handles.fetch_add(1, Ordering::Relaxed);
        Self {
            inner: Arc::clone(&self.inner),
            session: self.session.clone(),
            session_expires_at: self.session_expires_at,
            protocol_version: self.protocol_version,
            capabilities: self.capabilities.clone(),
        }
    }
}

impl Drop for WorkerClient {
    fn drop(&mut self) {
        if self.inner.handles.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.inner.close.cancel();
        }
    }
}

impl fmt::Debug for WorkerClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkerClient")
            .field("protocol_version", &self.protocol_version)
            .field("session", &"[REDACTED]")
            .finish()
    }
}
