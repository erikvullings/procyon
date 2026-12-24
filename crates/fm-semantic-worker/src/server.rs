use super::*;

pub(crate) struct RuntimeState {
    pub(crate) text_embedding_backend: Option<Arc<TextEmbeddingBackend>>,
    pub(crate) photo_backend: Option<Arc<dyn photo_ipc::WorkerPhotoBackend>>,
    pub(crate) config: WorkerConfig,
    pub(crate) draining: AtomicBool,
    pub(crate) shutdown: CancellationToken,
    pub(crate) next_session: AtomicU64,
    pub(crate) next_job: AtomicU64,
    pub(crate) ingestion_backend: Option<Arc<dyn WorkerIngestionBackend>>,
    pub(crate) query_backend: Option<Arc<dyn WorkerQueryBackend>>,
    pub(crate) knowledge_backend: Option<Arc<dyn WorkerKnowledgeBackend>>,
    pub(crate) corpus_theme_backend: Option<Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>>,
    pub(crate) documents: Mutex<Vec<Arc<Document>>>,
    pub(crate) jobs: Mutex<Arc<HashMap<String, Arc<Job>>>>,
    pub(crate) connections: watch::Sender<usize>,
    pub(crate) authenticated_connections: AtomicUsize,
    pub(crate) session_gate: Mutex<()>,
    pub(crate) active_atomic: AtomicUsize,
    pub(crate) atomic_finished: Notify,
    pub(crate) concurrency: Arc<Semaphore>,
    pub(crate) pdf_spool_concurrency: Arc<Semaphore>,
}

#[derive(Clone)]
pub(crate) struct Document {
    pub(crate) tenant_id: String,
    pub(crate) library_id: String,
    pub(crate) document_id: String,
    pub(crate) metadata: BTreeMap<String, String>,
    pub(crate) content: Vec<u8>,
}

pub(crate) struct Job {
    pub(crate) tenant_id: String,
    pub(crate) library_id: String,
    pub(crate) document_id: String,
}

pub(crate) struct PendingIngestion {
    pub(crate) request_id: String,
    pub(crate) scope: v1::ResourceScope,
    pub(crate) start: v1::IngestionStart,
    pub(crate) content: PendingContent,
    pub(crate) budget: StreamBudget,
    pub(crate) digest: Option<Sha256>,
    pub(crate) next_sequence: u64,
    pub(crate) deadline: tokio::time::Instant,
    pub(crate) cancellation: CancellationToken,
    pub(crate) stream_finished: CancellationToken,
    pub(crate) _permit: OwnedSemaphorePermit,
    pub(crate) _pdf_spool_permit: Option<OwnedSemaphorePermit>,
}

pub(crate) enum PendingContent {
    Memory(Vec<u8>),
    PdfSpool(tokio::fs::File),
}

pub(crate) struct ConnectionState {
    pub(crate) ingestions: AsyncMutex<HashMap<u64, PendingIngestion>>,
    pub(crate) cancellations: Mutex<HashMap<String, CancellationToken>>,
    pub(crate) session: Mutex<Option<AuthenticatedSession>>,
    pub(crate) negotiated: AtomicBool,
    pub(crate) authenticated: AtomicBool,
    pub(crate) disconnected: CancellationToken,
}

pub(crate) struct AuthenticatedSession {
    pub(crate) session_id: String,
    pub(crate) token: Vec<u8>,
    pub(crate) expires_at: Option<tokio::time::Instant>,
}

pub(crate) struct PendingIngestionExpiration {
    pub(crate) correlation_id: u64,
    pub(crate) request_id: String,
    pub(crate) deadline: tokio::time::Instant,
    pub(crate) cancellation: CancellationToken,
    pub(crate) stream_finished: CancellationToken,
    pub(crate) state: Arc<RuntimeState>,
    pub(crate) connection: Arc<ConnectionState>,
    pub(crate) writer: Arc<ConnectionWriter>,
}

pub(crate) enum StreamPreparationError {
    Cancelled,
    Deadline,
    Limit(LimitError),
    Backend,
}

/// Cancellation ownership of one cancellable request, decided on the
/// connection read loop before the handler is spawned.
pub(crate) enum RequestRegistration {
    Unregistered,
    Registered(CancellationToken),
    Duplicate,
}

pub(crate) struct RequestRegistrationGuard {
    pub(crate) connection: Arc<ConnectionState>,
    pub(crate) request_id: String,
}

/// Deterministic encoded-byte budget for one knowledge response payload.
///
/// The negotiated maximum applies to the whole server frame, so the payload
/// budget subtracts a fixed allowance for the frame envelope (correlation id,
/// payload tag, and length prefix). Reserving a constant keeps the budget
/// deterministic and independent of the response contents.
pub(crate) const fn knowledge_response_budget(limits: ProtocolLimits) -> usize {
    const FRAME_ENVELOPE_BYTES: usize = 64;
    limits
        .max_message_bytes()
        .saturating_sub(FRAME_ENVELOPE_BYTES)
}

/// Maps a typed retrieval failure onto a sanitized protocol error.
pub(crate) fn knowledge_retrieval_error(
    error: &knowledge_retrieval::KnowledgeRetrievalError,
) -> v1::ProtocolError {
    use knowledge_retrieval::KnowledgeRetrievalError as RetrievalError;
    match error {
        RetrievalError::Cancelled => {
            protocol_error(v1::ErrorCode::Cancelled, "knowledge retrieval cancelled")
        }
        RetrievalError::EmptyQuery
        | RetrievalError::TooManyQueries { .. }
        | RetrievalError::InvalidPolicy
        | RetrievalError::InvalidFacetFilter
        | RetrievalError::Storage(crate::semantic_storage::StorageError::InvalidFacetFilter(_)) => {
            protocol_error(v1::ErrorCode::InvalidRequest, error.to_string())
        }
        RetrievalError::UnboundedSourceRestriction { .. } => {
            protocol_error(v1::ErrorCode::LimitExceeded, error.to_string())
        }
        RetrievalError::SemanticUnavailable
        | RetrievalError::FullTextUnavailable
        | RetrievalError::RetrievalUnavailable => {
            protocol_error(v1::ErrorCode::Unavailable, error.to_string())
        }
        _ => protocol_error(v1::ErrorCode::Internal, "knowledge retrieval failed"),
    }
}

impl Drop for RequestRegistrationGuard {
    fn drop(&mut self) {
        self.connection
            .cancellations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.request_id);
    }
}

/// Isolated worker serving only platform-local IPC.
pub struct WorkerServer {
    pub(crate) state: Arc<RuntimeState>,
}

impl WorkerServer {
    /// Creates a worker using the deterministic in-memory fake engine.
    #[must_use]
    pub fn new(config: WorkerConfig) -> Self {
        Self::with_optional_backends(config, None, None)
    }

    /// Creates a worker backed by the durable ingestion pipeline.
    #[must_use]
    pub fn with_ingestion_backend(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
    ) -> Self {
        Self::with_optional_backends(config, Some(ingestion_backend), None)
    }

    /// Creates a worker backed by dense retrieval while retaining fake
    /// ingestion, primarily for independently testing query deployments.
    #[must_use]
    pub fn with_query_backend(
        config: WorkerConfig,
        query_backend: Arc<dyn WorkerQueryBackend>,
    ) -> Self {
        Self::with_optional_backends(config, None, Some(query_backend))
    }

    /// Creates a worker backed by durable ingestion and dense retrieval.
    #[must_use]
    pub fn with_backends(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
        query_backend: Arc<dyn WorkerQueryBackend>,
    ) -> Self {
        Self::with_optional_backends(config, Some(ingestion_backend), Some(query_backend))
    }

    /// Creates a worker backed by durable ingestion, dense retrieval, and
    /// bounded hybrid knowledge retrieval.
    #[must_use]
    pub fn with_all_backends(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
        query_backend: Arc<dyn WorkerQueryBackend>,
        knowledge_backend: Arc<dyn WorkerKnowledgeBackend>,
    ) -> Self {
        Self::compose(
            config,
            Some(ingestion_backend),
            Some(query_backend),
            Some(knowledge_backend),
            None,
        )
    }

    /// Creates a worker backed by durable ingestion, dense retrieval, hybrid
    /// knowledge retrieval, and corpus themes.
    #[must_use]
    pub fn with_all_backends_and_themes(
        config: WorkerConfig,
        ingestion_backend: Arc<dyn WorkerIngestionBackend>,
        query_backend: Arc<dyn WorkerQueryBackend>,
        knowledge_backend: Arc<dyn WorkerKnowledgeBackend>,
        corpus_theme_backend: Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>,
    ) -> Self {
        Self::compose(
            config,
            Some(ingestion_backend),
            Some(query_backend),
            Some(knowledge_backend),
            Some(corpus_theme_backend),
        )
    }

    /// Creates a worker backed by knowledge retrieval only, primarily for
    /// independently testing search deployments.
    #[must_use]
    pub fn with_knowledge_backend(
        config: WorkerConfig,
        knowledge_backend: Arc<dyn WorkerKnowledgeBackend>,
    ) -> Self {
        Self::compose(config, None, None, Some(knowledge_backend), None)
    }

    /// Creates a worker backed by corpus themes only, primarily for
    /// independently testing the theme route.
    #[must_use]
    pub fn with_corpus_theme_backend(
        config: WorkerConfig,
        corpus_theme_backend: Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>,
    ) -> Self {
        Self::compose(config, None, None, None, Some(corpus_theme_backend))
    }

    pub(crate) fn with_optional_backends(
        config: WorkerConfig,
        ingestion_backend: Option<Arc<dyn WorkerIngestionBackend>>,
        query_backend: Option<Arc<dyn WorkerQueryBackend>>,
    ) -> Self {
        Self::compose(config, ingestion_backend, query_backend, None, None)
    }

    pub(crate) fn compose(
        config: WorkerConfig,
        ingestion_backend: Option<Arc<dyn WorkerIngestionBackend>>,
        query_backend: Option<Arc<dyn WorkerQueryBackend>>,
        knowledge_backend: Option<Arc<dyn WorkerKnowledgeBackend>>,
        corpus_theme_backend: Option<Arc<dyn corpus_theme_ipc::WorkerCorpusThemeBackend>>,
    ) -> Self {
        let concurrency = Arc::new(Semaphore::new(config.limits.max_concurrent_requests()));
        let (connections, _) = watch::channel(0);
        Self {
            state: Arc::new(RuntimeState {
                text_embedding_backend: None,
                photo_backend: None,
                config,
                draining: AtomicBool::new(false),
                shutdown: CancellationToken::new(),
                next_session: AtomicU64::new(1),
                next_job: AtomicU64::new(1),
                ingestion_backend,
                query_backend,
                knowledge_backend,
                corpus_theme_backend,
                documents: Mutex::new(Vec::new()),
                jobs: Mutex::new(Arc::new(HashMap::new())),
                connections,
                authenticated_connections: AtomicUsize::new(0),
                session_gate: Mutex::new(()),
                active_atomic: AtomicUsize::new(0),
                atomic_finished: Notify::new(),
                concurrency,
                pdf_spool_concurrency: Arc::new(Semaphore::new(1)),
            }),
        }
    }

    #[cfg(any(test, feature = "semantic-runtime"))]
    pub(crate) fn with_text_embeddings(
        mut self,
        preprocessing: &str,
        queries: Arc<dyn ingestion::EmbeddingProvider>,
        passages: Arc<dyn ingestion::EmbeddingProvider>,
    ) -> Self {
        let fingerprint = format!(
            "text-embeddings/1
{preprocessing}
{:?}
{:?}",
            queries.identity(),
            passages.identity()
        );
        Arc::get_mut(&mut self.state)
            .expect("unshared worker during construction")
            .text_embedding_backend = Some(Arc::new(TextEmbeddingBackend {
            model: blake3::hash(fingerprint.as_bytes()).to_hex().to_string(),
            queries,
            passages,
        }));
        self
    }

    /// Serves photo-vector operations (task 0425) from `backend`.
    #[must_use]
    pub fn with_photo_vectors(mut self, backend: Arc<dyn photo_ipc::WorkerPhotoBackend>) -> Self {
        Arc::get_mut(&mut self.state)
            .expect("unshared worker during construction")
            .photo_backend = Some(backend);
        self
    }

    /// Binds the local endpoint and serves until graceful or idle shutdown.
    ///
    /// # Errors
    ///
    /// Returns a typed endpoint, permission, or transport failure.
    pub async fn run(self) -> Result<(), ServerError> {
        run_local(self.state).await
    }
}

pub(crate) async fn serve_connection(
    stream: BoxedIo,
    state: Arc<RuntimeState>,
) -> Result<(), ServerError> {
    struct ConnectionGuard {
        state: Arc<RuntimeState>,
        connection: Arc<ConnectionState>,
    }
    impl Drop for ConnectionGuard {
        fn drop(&mut self) {
            let _session_gate = self
                .state
                .session_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cancel_connection_work(&self.connection);
            if self
                .connection
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
                .is_some()
            {
                self.state
                    .authenticated_connections
                    .fetch_sub(1, Ordering::AcqRel);
            }
            self.state
                .connections
                .send_modify(|count| *count = count.saturating_sub(1));
        }
    }

    let (mut reader, writer) = tokio::io::split(stream);
    let connection = Arc::new(ConnectionState {
        ingestions: AsyncMutex::new(HashMap::new()),
        cancellations: Mutex::new(HashMap::new()),
        session: Mutex::new(None),
        negotiated: AtomicBool::new(false),
        authenticated: AtomicBool::new(false),
        disconnected: CancellationToken::new(),
    });
    let writer = Arc::new(ConnectionWriter {
        transport: AsyncMutex::new(writer),
        disconnected: connection.disconnected.clone(),
    });
    let _guard = ConnectionGuard {
        state: Arc::clone(&state),
        connection: Arc::clone(&connection),
    };
    let handshake_deadline = deadline_after(
        state
            .config
            .limits
            .deadline(fm_semantic_protocol::DeadlineKind::Request),
    );
    loop {
        let read =
            read_frame::<_, v1::ClientFrame>(&mut reader, state.config.limits.max_message_bytes());
        let result = tokio::select! {
            () = state.shutdown.cancelled() => return Ok(()),
            () = connection.disconnected.cancelled() => return Ok(()),
            result = async {
                if connection.authenticated.load(Ordering::Acquire) {
                    tokio::time::timeout(
                        state
                            .config
                            .limits
                            .deadline(fm_semantic_protocol::DeadlineKind::Stream),
                        read,
                    )
                    .await
                } else {
                    tokio::time::timeout_at(handshake_deadline, read).await
                }
            } => result,
        };
        let frame = match result {
            Err(_) => {
                cancel_connection_work(&connection);
                return Ok(());
            }
            Ok(Ok(frame)) => frame,
            Ok(Err(FrameError::Io(error)))
                if matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::BrokenPipe
                ) =>
            {
                cancel_connection_work(&connection);
                return Ok(());
            }
            Ok(Err(error)) => return Err(error.into()),
        };
        let connection_state = Arc::clone(&state);
        let request_connection = Arc::clone(&connection);
        let connection_writer = Arc::clone(&writer);
        if matches!(
            &frame.payload,
            Some(
                v1::client_frame::Payload::Ingestion(_)
                    | v1::client_frame::Payload::Cancel(_)
                    | v1::client_frame::Payload::Shutdown(_)
            )
        ) || matches!(
            &frame.payload,
            Some(v1::client_frame::Payload::Query(_))
                if state.draining.load(Ordering::Acquire)
        ) {
            handle_frame(
                frame,
                connection_state,
                request_connection,
                connection_writer,
                None,
                RequestRegistration::Unregistered,
            )
            .await;
        } else {
            let Ok(permit) = Arc::clone(&state.concurrency).try_acquire_owned() else {
                send_error(
                    &writer,
                    frame.correlation_id,
                    protocol_error(
                        v1::ErrorCode::LimitExceeded,
                        "concurrent request limit reached",
                    ),
                    state.config.limits,
                )
                .await;
                continue;
            };
            let request_registration = match &frame.payload {
                Some(v1::client_frame::Payload::Query(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !state.draining.load(Ordering::Acquire)
                        && !connection.disconnected.is_cancelled()
                        && validate_query(request).is_ok() =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                // Knowledge retrieval registers its cancellation on the read
                // loop, exactly like an ordinary query: a cancel frame that
                // arrives immediately after the search frame is then always
                // observed by the running search instead of racing the spawned
                // handler task.
                Some(v1::client_frame::Payload::KnowledgeSearch(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && validate_knowledge_search(request).is_ok() =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                Some(
                    v1::client_frame::Payload::CorpusThemes(request)
                    | v1::client_frame::Payload::TypedCorpusThemes(request),
                ) if session_matches(&connection, request.session.as_ref())
                    && !connection.disconnected.is_cancelled()
                    && !request.request_id.is_empty() =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                Some(v1::client_frame::Payload::TextEmbeddings(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && !request.request_id.is_empty()
                        && request.request_id.len() <= 128 =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                Some(v1::client_frame::Payload::PhotoVectors(request))
                    if session_matches(&connection, request.session.as_ref())
                        && !connection.disconnected.is_cancelled()
                        && !request.request_id.is_empty()
                        && request.request_id.len() <= 128 =>
                {
                    match register_cancellation(&connection, &request.request_id) {
                        Some(cancellation) => RequestRegistration::Registered(cancellation),
                        None => RequestRegistration::Duplicate,
                    }
                }
                _ => RequestRegistration::Unregistered,
            };
            let handshake = matches!(
                &frame.payload,
                Some(
                    v1::client_frame::Payload::Negotiate(_)
                        | v1::client_frame::Payload::OpenSession(_)
                )
            );
            let handle = async move {
                handle_frame(
                    frame,
                    connection_state,
                    request_connection,
                    connection_writer,
                    Some(permit),
                    request_registration,
                )
                .await;
            };
            if handshake {
                // Release the permit before reading the next handshake frame.
                handle.await;
            } else {
                tokio::spawn(handle);
            }
        }
    }
}

pub(crate) async fn run_text_embeddings(
    request: v1::TextEmbeddingRequest,
    state: &RuntimeState,
    connection: &Arc<ConnectionState>,
    registration: RequestRegistration,
) -> Result<v1::TextEmbeddingResponse, v1::ProtocolError> {
    if !session_matches(connection, request.session.as_ref()) {
        return Err(protocol_error(
            v1::ErrorCode::Unauthenticated,
            "session rejected",
        ));
    }
    let RequestRegistration::Registered(cancellation) = registration else {
        return Err(protocol_error(
            v1::ErrorCode::InvalidRequest,
            "request identifier is missing or already active",
        ));
    };
    let _registration = RequestRegistrationGuard {
        connection: Arc::clone(connection),
        request_id: request.request_id.clone(),
    };
    if state.draining.load(Ordering::Acquire) {
        return Err(protocol_error(
            v1::ErrorCode::Unavailable,
            "semantic worker is draining",
        ));
    }
    let backend = state.text_embedding_backend.clone().ok_or_else(|| {
        protocol_error(
            v1::ErrorCode::Unavailable,
            "text embeddings are unavailable",
        )
    })?;
    if request.inputs.is_empty() {
        return backend.embed(request, &cancellation);
    }
    let _cancel_on_exit = cancellation.clone().drop_guard();
    let task_cancellation = cancellation.clone();
    let task = tokio::task::spawn_blocking(move || backend.embed(request, &task_cancellation));
    tokio::select! {
        () = connection.disconnected.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "text embedding cancelled")),
        () = cancellation.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "text embedding cancelled")),
        result = tokio::time::timeout(state.config.limits.deadline(DeadlineKind::Request), task) => match result {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(protocol_error(v1::ErrorCode::Internal, "text embedding failed")),
            Err(_) => Err(protocol_error(v1::ErrorCode::DeadlineExceeded, "text embedding deadline exceeded")),
        },
    }
}

pub(crate) async fn run_photo_vectors(
    request: v1::PhotoVectorRequest,
    state: &RuntimeState,
    connection: &Arc<ConnectionState>,
    registration: RequestRegistration,
) -> Result<v1::PhotoVectorResponse, v1::ProtocolError> {
    if !session_matches(connection, request.session.as_ref()) {
        return Err(protocol_error(
            v1::ErrorCode::Unauthenticated,
            "session rejected",
        ));
    }
    let RequestRegistration::Registered(cancellation) = registration else {
        return Err(protocol_error(
            v1::ErrorCode::InvalidRequest,
            "request identifier is missing or already active",
        ));
    };
    let _registration = RequestRegistrationGuard {
        connection: Arc::clone(connection),
        request_id: request.request_id.clone(),
    };
    if state.draining.load(Ordering::Acquire) {
        return Err(protocol_error(
            v1::ErrorCode::Unavailable,
            "semantic worker is draining",
        ));
    }
    let backend = state.photo_backend.clone().ok_or_else(|| {
        protocol_error(v1::ErrorCode::Unavailable, "photo vectors are unavailable")
    })?;
    let (Some(scope), Some(operation)) = (request.scope, request.operation) else {
        return Err(protocol_error(
            v1::ErrorCode::InvalidRequest,
            "photo request needs a scope and an operation",
        ));
    };
    let _cancel_on_exit = cancellation.clone().drop_guard();
    let task_cancellation = cancellation.clone();
    let task =
        tokio::task::spawn_blocking(move || backend.execute(&scope, operation, &task_cancellation));
    tokio::select! {
        () = connection.disconnected.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "photo operation cancelled")),
        () = cancellation.cancelled() => Err(protocol_error(v1::ErrorCode::Cancelled, "photo operation cancelled")),
        result = tokio::time::timeout(state.config.limits.deadline(DeadlineKind::Request), task) => match result {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(protocol_error(v1::ErrorCode::Internal, "photo operation failed")),
            Err(_) => Err(protocol_error(v1::ErrorCode::DeadlineExceeded, "photo operation deadline exceeded")),
        },
    }
}
