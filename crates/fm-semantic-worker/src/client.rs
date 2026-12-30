use super::*;
use crate::corpus_theme_proto;

fn theme_wire_error(error: corpus_theme_ipc::ThemeWireError) -> ClientError {
    let code = match &error {
        corpus_theme_ipc::ThemeWireError::ResponseTooLarge { .. }
        | corpus_theme_ipc::ThemeWireError::ResponseTruncated => v1::ErrorCode::LimitExceeded,
        _ => v1::ErrorCode::InvalidRequest,
    };
    ClientError::Remote {
        code,
        message: error.to_string(),
    }
}

impl WorkerClient {
    /// Connects, negotiates version one, and authenticates a reusable session.
    ///
    /// # Errors
    ///
    /// Returns typed local transport, compatibility, or authentication errors.
    pub async fn connect(endpoint: &Endpoint, secret: LaunchSecret) -> Result<Self, ClientError> {
        Self::connect_with_versions(endpoint, secret, 1, 1).await
    }

    /// Connects with an explicit inclusive caller protocol range.
    ///
    /// # Errors
    ///
    /// Returns typed local transport, compatibility, or authentication errors.
    pub async fn connect_with_versions(
        endpoint: &Endpoint,
        secret: LaunchSecret,
        minimum_version: u32,
        maximum_version: u32,
    ) -> Result<Self, ClientError> {
        let stream = connect_local(endpoint).await?;
        let (mut reader, writer) = tokio::io::split(stream);
        let inner = Arc::new(ClientInner {
            writer: AsyncMutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            limits: RwLock::new(ProtocolLimits::default()),
            handles: AtomicUsize::new(1),
            close: CancellationToken::new(),
        });
        let reader_inner = Arc::clone(&inner);
        tokio::spawn(async move {
            loop {
                let frame = tokio::select! {
                    () = reader_inner.close.cancelled() => break,
                    result = read_frame::<_, v1::ServerFrame>(
                        &mut reader,
                        reader_inner.limits().max_message_bytes(),
                    ) => match result {
                        Ok(frame) => frame,
                        Err(_) => break,
                    }
                };
                let pending = reader_inner
                    .pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&frame.correlation_id)
                    .cloned();
                if let Some(pending) = pending {
                    if matches!(
                        &frame.payload,
                        Some(
                            v1::server_frame::Payload::StreamEnd(_)
                                | v1::server_frame::Payload::Error(_)
                        )
                    ) {
                        pending.completed.store(true, Ordering::Release);
                    }
                    let correlation_id = frame.correlation_id;
                    if pending.sender.send(frame).await.is_err() {
                        reader_inner
                            .pending
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .remove(&correlation_id);
                    }
                }
            }
            reader_inner
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        });
        let mut client = Self {
            inner,
            session: v1::SessionContext::default(),
            session_expires_at: None,
            protocol_version: 0,
            capabilities: BTreeSet::new(),
        };
        let negotiated = client
            .unary(v1::client_frame::Payload::Negotiate(v1::NegotiateRequest {
                minimum_version,
                maximum_version,
                requested_capabilities: all_capabilities(),
            }))
            .await?;
        let v1::server_frame::Payload::Negotiated(response) = negotiated else {
            return Err(ClientError::UnexpectedResponse);
        };
        if response.selected_version < minimum_version
            || response.selected_version > maximum_version
        {
            return Err(ClientError::InvalidNegotiatedVersion);
        }
        client.protocol_version = response.selected_version;
        client.capabilities = response
            .capabilities
            .iter()
            .filter_map(|value| v1::Capability::try_from(*value).ok())
            .filter(|capability| *capability != v1::Capability::Unspecified)
            .collect();
        let limits = response
            .limits
            .as_ref()
            .ok_or(ClientError::UnexpectedResponse)
            .and_then(|limits| ProtocolLimits::from_negotiated(limits).map_err(Into::into))?;
        *client
            .inner
            .limits
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = limits;
        let opened = client
            .unary(v1::client_frame::Payload::OpenSession(
                v1::OpenSessionRequest {
                    authentication_token: secret.as_bytes().to_vec(),
                },
            ))
            .await?;
        let v1::server_frame::Payload::SessionOpened(response) = opened else {
            return Err(ClientError::UnexpectedResponse);
        };
        client.session = v1::SessionContext {
            session_id: response.session_id,
            session_token: response.session_token,
        };
        client.session_expires_at = (response.expires_at_unix_ms != 0)
            .then(|| {
                tokio::time::Instant::now().checked_add(Duration::from_millis(
                    response.expires_at_unix_ms.saturating_sub(now_millis()),
                ))
            })
            .flatten();
        Ok(client)
    }

    /// Whether the authenticated session has reached the worker-issued deadline.
    #[must_use]
    pub fn session_is_expired(&self) -> bool {
        self.session_expires_at
            .is_some_and(|expires_at| tokio::time::Instant::now() >= expires_at)
    }

    /// Returns the negotiated protocol version.
    #[must_use]
    pub const fn protocol_version(&self) -> u32 {
        self.protocol_version
    }

    /// Whether the connected worker negotiated one optional capability.
    ///
    /// A rolling-compatible worker may speak this protocol version without
    /// implementing every optional capability, so callers must ask before
    /// issuing an optional RPC rather than inferring support from the version.
    #[must_use]
    pub fn supports(&self, capability: v1::Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// Maximum PDF source bytes offered by this authenticated worker session.
    #[must_use]
    pub fn max_pdf_ingestion_bytes(&self) -> u64 {
        self.inner.limits().max_ingestion_bytes("application/pdf")
    }

    /// Reads authenticated worker health.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or remote protocol failure.
    pub async fn health(&self) -> Result<WorkerHealth, ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::Health(v1::HealthRequest {
                session: Some(self.session.clone()),
            }))
            .await?;
        match payload {
            v1::server_frame::Payload::Health(response) => {
                match v1::HealthStatus::try_from(response.status)
                    .unwrap_or(v1::HealthStatus::Unspecified)
                {
                    v1::HealthStatus::Serving => Ok(WorkerHealth::Serving),
                    v1::HealthStatus::Degraded => Ok(WorkerHealth::Degraded),
                    v1::HealthStatus::Draining => Ok(WorkerHealth::Draining),
                    v1::HealthStatus::Unspecified => Err(ClientError::UnexpectedResponse),
                }
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Executes one bounded hybrid knowledge retrieval over the authenticated
    /// channel.
    ///
    /// The caller owns planning and authorization: `request` already carries
    /// host-authorized tenant/library/root filters and bounded planned queries.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, capability, or protocol
    /// failure.
    pub async fn knowledge_search(
        &self,
        request_id: &str,
        request: &knowledge_retrieval::KnowledgeRetrievalRequest,
    ) -> Result<knowledge_retrieval::KnowledgeRetrieval, ClientError> {
        self.require_knowledge_capability()?;
        self.require_facet_filter_capability(
            !request.facet_filters.is_empty()
                || request
                    .scopes
                    .iter()
                    .any(|scope| !scope.filters.facet_filters.is_empty()),
        )?;
        let payload = self
            .unary(v1::client_frame::Payload::KnowledgeSearch(
                knowledge_ipc::request_to_wire(
                    self.session.clone(),
                    request_id.to_owned(),
                    request,
                ),
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::KnowledgeResult(response) => {
                knowledge_ipc::response_from_wire(&response)
                    .map_err(|_| ClientError::UnexpectedResponse)
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Reports the worker's independent full-text and query-embedding
    /// availability without executing a retrieval.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or protocol failure.
    pub async fn knowledge_capabilities(
        &self,
    ) -> Result<knowledge_retrieval::KnowledgeCapabilities, ClientError> {
        self.require_knowledge_capability()?;
        let payload = self
            .unary(v1::client_frame::Payload::KnowledgeCapabilities(
                v1::KnowledgeCapabilitiesRequest {
                    session: Some(self.session.clone()),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::KnowledgeCapabilities(capabilities) => {
                Ok(knowledge_retrieval::KnowledgeCapabilities {
                    full_text: capabilities.full_text,
                    query_embeddings: capabilities.query_embeddings,
                })
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Requests the active text embedding identity or embeds a bounded, path-free batch.
    ///
    /// # Errors
    ///
    /// Returns a typed failure if the worker lacks this capability, its model changed, or the
    /// authenticated request failed.
    pub async fn text_embeddings(
        &self,
        inputs: &[String],
        query: bool,
        expected_model: &str,
    ) -> Result<(String, Vec<Vec<f32>>), ClientError> {
        let capability = v1::Capability::TextEmbeddings;
        if !self.supports(capability) {
            return Err(ClientError::CapabilityUnavailable { capability });
        }
        let payload = self
            .unary(v1::client_frame::Payload::TextEmbeddings(
                v1::TextEmbeddingRequest {
                    session: Some(self.session.clone()),
                    request_id: format!(
                        "text-embedding-{}",
                        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
                    ),
                    inputs: inputs.to_vec(),
                    query,
                    expected_model: expected_model.to_owned(),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::TextEmbeddings(response)
                if !response.model.is_empty()
                    && (expected_model.is_empty() || response.model == expected_model)
                    && response.vectors.len() == inputs.len()
                    && response.vectors.iter().all(|vector| {
                        !vector.values.is_empty()
                            && vector.values.iter().all(|value| value.is_finite())
                    }) =>
            {
                Ok((
                    response.model,
                    response
                        .vectors
                        .into_iter()
                        .map(|vector| vector.values)
                        .collect(),
                ))
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Runs one photo-vector operation (task 0425) for `scope`.
    ///
    /// # Errors
    ///
    /// A typed failure when the worker lacks the capability (an E5 library cannot embed images)
    /// or the request failed.
    pub async fn photo_vectors(
        &self,
        scope: IngestionScope,
        operation: v1::photo_vector_request::Operation,
    ) -> Result<v1::photo_vector_response::Result, ClientError> {
        let capability = v1::Capability::PhotoVectors;
        if !self.supports(capability) {
            return Err(ClientError::CapabilityUnavailable { capability });
        }
        let payload = self
            .unary(v1::client_frame::Payload::PhotoVectors(
                v1::PhotoVectorRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: scope.tenant_id,
                        library_id: scope.library_id,
                    }),
                    request_id: format!(
                        "photo-vectors-{}",
                        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
                    ),
                    operation: Some(operation),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::PhotoVectors(response) => {
                response.result.ok_or(ClientError::UnexpectedResponse)
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Executes one corpus-theme operation over the authenticated channel.
    ///
    /// The caller owns authorization: the scope already lists the exact
    /// authorized sources. Analysis may run for minutes on a large corpus, so
    /// it uses the stream deadline.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, capability, or protocol
    /// failure.
    pub async fn corpus_themes(
        &self,
        request_id: &str,
        request: &corpus_theme_ipc::ThemeRequest,
    ) -> Result<corpus_theme_ipc::ThemeResponse, ClientError> {
        self.corpus_themes_with_progress(request_id, request, |_, _| {})
            .await
    }

    /// Executes a corpus-theme operation and receives ordered progress updates.
    /// Typed workers use streamed protobuf responses; older workers retain the
    /// legacy JSON request/response path.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, capability, or protocol failure.
    pub async fn corpus_themes_with_progress(
        &self,
        request_id: &str,
        request: &corpus_theme_ipc::ThemeRequest,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<corpus_theme_ipc::ThemeResponse, ClientError> {
        if let corpus_theme_ipc::ThemeRequest::LabelConcepts { config, .. } = request
            && let Err(error) = config.validate()
        {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::InvalidRequest,
                message: error.to_string(),
            });
        }
        let scope = match request {
            corpus_theme_ipc::ThemeRequest::Status { scope }
            | corpus_theme_ipc::ThemeRequest::Analyze { scope, .. }
            | corpus_theme_ipc::ThemeRequest::Sources { scope, .. }
            | corpus_theme_ipc::ThemeRequest::Concepts { scope, .. }
            | corpus_theme_ipc::ThemeRequest::LabelConcepts { scope, .. }
            | corpus_theme_ipc::ThemeRequest::RecordAnalystDecision { scope, .. }
            | corpus_theme_ipc::ThemeRequest::AnalystExamples { scope, .. }
            | corpus_theme_ipc::ThemeRequest::ConceptReviewSample { scope, .. }
            | corpus_theme_ipc::ThemeRequest::Gaps { scope, .. }
            | corpus_theme_ipc::ThemeRequest::ConceptVectorsStored { scope, .. }
            | corpus_theme_ipc::ThemeRequest::StoreConceptVectors { scope, .. }
            | corpus_theme_ipc::ThemeRequest::ChunkEvidence { scope, .. }
            | corpus_theme_ipc::ThemeRequest::ConceptAnalysis { scope, .. }
            | corpus_theme_ipc::ThemeRequest::ConceptRecords { scope, .. } => scope,
        };
        self.require_facet_filter_capability(!scope.facet_filters.is_empty())?;
        let has_vector_inputs = match request {
            corpus_theme_ipc::ThemeRequest::LabelConcepts { concepts, .. } => !concepts.is_empty(),
            _ => false,
        };
        if matches!(
            request,
            corpus_theme_ipc::ThemeRequest::LabelConcepts { .. }
        ) {
            // Older workers ignore kind/text, treat every vector as a separate concept, or ignore
            // example semantics. Do not fall back to their legacy JSON labeller for vector inputs:
            // return CapabilityUnavailable so the host can reject an unverified legacy generation
            // instead of presenting it as current. Lexical-only requests do not need those vector
            // capabilities. Ordinary embedding unavailability still uses the host's not-labelled
            // fallback.
            if has_vector_inputs && !self.supports(v1::Capability::MultiVectorLabelling) {
                return Err(ClientError::CapabilityUnavailable {
                    capability: v1::Capability::MultiVectorLabelling,
                });
            }
            if !self.supports(v1::Capability::TypedCorpusThemes) {
                return Err(ClientError::CapabilityUnavailable {
                    capability: v1::Capability::TypedCorpusThemes,
                });
            }
            if has_vector_inputs && !self.supports(v1::Capability::ExampleVectorLabelling) {
                return Err(ClientError::CapabilityUnavailable {
                    capability: v1::Capability::ExampleVectorLabelling,
                });
            }
            if let corpus_theme_ipc::ThemeRequest::LabelConcepts {
                lexical_labels,
                config,
                ..
            } = request
                && (!lexical_labels.is_empty() || config.requires_options())
                && !self.supports(v1::Capability::LexicalLabelling)
            {
                return Err(ClientError::CapabilityUnavailable {
                    capability: v1::Capability::LexicalLabelling,
                });
            }
        }
        let typed_wire = corpus_theme_proto::request_to_wire(
            request,
            self.session.clone(),
            request_id.to_owned(),
        );
        if self.supports(v1::Capability::TypedCorpusThemes)
            && let Some(wire) = typed_wire
        {
            let mut assembler = corpus_theme_proto::ThemeResponseAssembler::default();
            self.request_stream(
                v1::client_frame::Payload::TypedCorpusThemes(wire),
                DeadlineKind::Stream,
                |payload| {
                    assembler
                        .push(payload, &mut progress)
                        .map_err(theme_wire_error)
                },
            )
            .await?;
            return assembler.finish().map_err(theme_wire_error);
        }
        if !self.supports(v1::Capability::CorpusThemes) {
            return Err(ClientError::CapabilityUnavailable {
                capability: v1::Capability::CorpusThemes,
            });
        }
        let payload = corpus_theme_ipc::encode_request(request)
            .map_err(|_| ClientError::UnexpectedResponse)?;
        let responses = self
            .request(
                v1::client_frame::Payload::CorpusThemes(v1::CorpusThemesRequest {
                    session: Some(self.session.clone()),
                    request_id: request_id.to_owned(),
                    payload,
                    ..Default::default()
                }),
                DeadlineKind::Stream,
            )
            .await?;
        match responses.as_slice() {
            [v1::server_frame::Payload::CorpusThemes(response)] => {
                corpus_theme_ipc::decode_response(&response.payload)
                    .map_err(|_| ClientError::UnexpectedResponse)
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    fn require_facet_filter_capability(&self, has_filters: bool) -> Result<(), ClientError> {
        if !has_filters || self.supports(v1::Capability::StructuredFacetFilters) {
            return Ok(());
        }
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::StructuredFacetFilters,
        })
    }

    /// Rejects a knowledge RPC that an older compatible worker cannot serve.
    pub(crate) fn require_knowledge_capability(&self) -> Result<(), ClientError> {
        if self.supports(v1::Capability::KnowledgeSearch) {
            return Ok(());
        }
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::KnowledgeSearch,
        })
    }

    /// Streams one provider-neutral document into the fake ingestion engine.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn ingest(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        media_type: &str,
        content: Vec<u8>,
    ) -> Result<String, ClientError> {
        self.ingest_with_pdf_images(
            request_id,
            scope,
            document_id,
            metadata,
            IngestionMedia {
                media_type,
                pdf_images_consented: false,
            },
            content,
        )
        .await
    }

    /// Streams a document with its host-authorized PDF image consent.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn ingest_with_pdf_images(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        media: IngestionMedia<'_>,
        content: Vec<u8>,
    ) -> Result<String, ClientError> {
        let length = u64::try_from(content.len()).unwrap_or(u64::MAX);
        if length > self.inner.limits().max_stream_bytes() {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::LimitExceeded,
                message: "ingestion stream exceeds its negotiated limit".to_owned(),
            });
        }
        self.ingest_reader(
            request_id,
            scope,
            document_id,
            metadata,
            media,
            std::io::Cursor::new(content),
            length,
            None,
        )
        .await
    }

    /// Streams a host-authorized PDF from a bounded reader without collecting it in memory.
    /// Verifies the complete SHA-256, declared length, and EOF before finishing the stream.
    /// Dropping this future cancels the outstanding worker request.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, integrity, cancellation, or limit error.
    #[expect(
        clippy::too_many_arguments,
        reason = "host-supplied PDF identity, consent, reader, and integrity are separate authority inputs"
    )]
    pub async fn ingest_pdf_reader<R: AsyncRead + Unpin>(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        pdf_images_consented: bool,
        reader: R,
        expected_bytes: u64,
        expected_sha256: [u8; 32],
    ) -> Result<String, ClientError> {
        self.ingest_reader(
            request_id,
            scope,
            document_id,
            metadata,
            IngestionMedia {
                media_type: "application/pdf",
                pdf_images_consented,
            },
            reader,
            expected_bytes,
            Some(expected_sha256),
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared implementation for legacy Vec and bounded PDF reader inputs"
    )]
    pub(crate) async fn ingest_reader<R: AsyncRead + Unpin>(
        &self,
        request_id: &str,
        scope: IngestionScope,
        document_id: &str,
        metadata: BTreeMap<String, String>,
        media: IngestionMedia<'_>,
        mut reader: R,
        expected_bytes: u64,
        expected_sha256: Option<[u8; 32]>,
    ) -> Result<String, ClientError> {
        if expected_bytes > self.inner.limits().max_ingestion_bytes(media.media_type) {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::LimitExceeded,
                message: "ingestion stream exceeds its negotiated limit".to_owned(),
            });
        }
        let deadline = deadline_after(self.inner.limits().deadline(DeadlineKind::Stream));
        let correlation_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let request_id = request_id.to_owned();
        let (mut receiver, mut pending_request) = self.register(
            correlation_id,
            Some(PendingCancellation {
                session: self.session.clone(),
                request_id: request_id.clone(),
            }),
        );
        let scope = Some(v1::ResourceScope {
            tenant_id: scope.tenant_id,
            library_id: scope.library_id,
        });
        self.send(
            correlation_id,
            v1::client_frame::Payload::Ingestion(v1::IngestionRequest {
                session: Some(self.session.clone()),
                scope: scope.clone(),
                request_id: request_id.clone(),
                payload: Some(v1::ingestion_request::Payload::Start(v1::IngestionStart {
                    document_id: document_id.to_owned(),
                    metadata: metadata
                        .into_iter()
                        .map(|(key, value)| v1::MetadataEntry { key, value })
                        .collect(),
                    media_type: media.media_type.to_owned(),
                    expected_content_bytes: expected_bytes,
                    pdf_images_consented: media.pdf_images_consented,
                    expected_sha256: expected_sha256.map_or_else(Vec::new, |hash| hash.to_vec()),
                })),
            }),
            deadline,
        )
        .await?;
        let chunk_size = self
            .inner
            .limits()
            .max_message_bytes()
            .saturating_sub(1024)
            .clamp(1, 1024 * 1024);
        let mut buffer = vec![0; chunk_size];
        let mut received = 0u64;
        let mut sequence = 0u64;
        let mut digest = Sha256::new();
        while received < expected_bytes {
            let remaining = usize::try_from(expected_bytes - received)
                .unwrap_or(usize::MAX)
                .min(chunk_size);
            let read = tokio::time::timeout_at(deadline, reader.read(&mut buffer[..remaining]))
                .await
                .map_err(|_| ClientError::Remote {
                    code: v1::ErrorCode::DeadlineExceeded,
                    message: "PDF reader deadline exceeded".to_owned(),
                })??;
            if read == 0 {
                return Err(ClientError::Remote {
                    code: v1::ErrorCode::InvalidRequest,
                    message: "source ended before declared length".to_owned(),
                });
            }
            if expected_sha256.is_some() {
                digest.update(&buffer[..read]);
            }
            received += read as u64;
            self.send_ingestion_chunk(
                correlation_id,
                scope.clone(),
                request_id.clone(),
                v1::FileContentChunk {
                    sequence,
                    content: buffer[..read].to_vec(),
                    end_of_stream: false,
                },
                deadline,
            )
            .await?;
            sequence = sequence
                .checked_add(1)
                .ok_or(ClientError::UnexpectedResponse)?;
        }
        let mut extra = [0u8; 1];
        let eof = tokio::time::timeout_at(deadline, reader.read(&mut extra))
            .await
            .map_err(|_| ClientError::Remote {
                code: v1::ErrorCode::DeadlineExceeded,
                message: "PDF reader deadline exceeded".to_owned(),
            })??;
        if eof != 0
            || expected_sha256.is_some_and(|expected| digest.finalize().as_slice() != expected)
        {
            return Err(ClientError::Remote {
                code: v1::ErrorCode::InvalidRequest,
                message: "PDF source length or SHA-256 changed while streaming".to_owned(),
            });
        }
        self.send_ingestion_chunk(
            correlation_id,
            scope,
            request_id,
            v1::FileContentChunk {
                sequence,
                content: Vec::new(),
                end_of_stream: true,
            },
            deadline,
        )
        .await?;
        let responses = self
            .collect(
                correlation_id,
                &mut receiver,
                deadline,
                &mut pending_request,
            )
            .await?;
        match responses.as_slice() {
            [v1::server_frame::Payload::IngestionAccepted(response)] => Ok(response.job_id.clone()),
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Executes a scoped query and collects its bounded result stream.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn query(
        &self,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum_results: u32,
    ) -> Result<Vec<SearchResult>, ClientError> {
        let request_id = format!(
            "query-{}",
            self.inner.next_id.fetch_add(1, Ordering::Relaxed)
        );
        self.query_with_request_id(&request_id, tenant_id, library_id, query, maximum_results)
            .await
    }

    /// Executes a scoped query with a caller-selected cancellation identifier.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn query_with_request_id(
        &self,
        request_id: &str,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum_results: u32,
    ) -> Result<Vec<SearchResult>, ClientError> {
        self.query_with_intent_and_request_id(
            request_id,
            tenant_id,
            library_id,
            query,
            maximum_results,
            v1::QueryIntent::Search,
        )
        .await
    }

    /// Executes a scoped text query with an explicit embedding prompt role.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, cancellation, or limit error.
    pub async fn query_with_intent_and_request_id(
        &self,
        request_id: &str,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum_results: u32,
        intent: v1::QueryIntent,
    ) -> Result<Vec<SearchResult>, ClientError> {
        let payloads = self
            .request(
                v1::client_frame::Payload::Query(v1::QueryRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                    request_id: request_id.to_owned(),
                    query: query.to_owned(),
                    maximum_results,
                    concept_query: None,
                    intent: intent as i32,
                }),
                DeadlineKind::Stream,
            )
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|payload| match payload {
                v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                    payload: Some(v1::query_event::Payload::Result(result)),
                }) => Some(SearchResult {
                    document_id: result.document_id,
                    score: result.score,
                    metadata: result
                        .metadata
                        .into_iter()
                        .map(|entry| (entry.key, entry.value))
                        .collect(),
                    excerpt: result.excerpt,
                }),
                _ => None,
            })
            .collect())
    }

    /// Executes a stable concept-folder query without embedding query text.
    pub async fn query_concepts_with_request_id(
        &self,
        request_id: &str,
        tenant_id: &str,
        library_id: &str,
        query: ConceptFolderQuery,
        maximum_results: u32,
    ) -> Result<Vec<SearchResult>, ClientError> {
        let payloads = self
            .request(
                v1::client_frame::Payload::Query(v1::QueryRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                    request_id: request_id.to_owned(),
                    query: String::new(),
                    maximum_results,
                    concept_query: Some(v1::ConceptQuery {
                        vocabulary_id: query.vocabulary_id,
                        concept_uris: query.concept_uris,
                        root_id: query.root_id,
                        workspace_id: query.workspace_id,
                        include_unavailable: query.include_unavailable,
                        offset: query.offset,
                    }),
                    intent: v1::QueryIntent::Search as i32,
                }),
                DeadlineKind::Stream,
            )
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|payload| match payload {
                v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                    payload: Some(v1::query_event::Payload::Result(result)),
                }) => Some(SearchResult {
                    document_id: result.document_id,
                    score: result.score,
                    metadata: result
                        .metadata
                        .into_iter()
                        .map(|entry| (entry.key, entry.value))
                        .collect(),
                    excerpt: result.excerpt,
                }),
                _ => None,
            })
            .collect())
    }

    /// Requests prompt cancellation of an operation owned by this session.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or remote protocol failure.
    pub async fn cancel(&self, request_id: &str) -> Result<bool, ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::Cancel(v1::CancelRequest {
                session: Some(self.session.clone()),
                request_id: request_id.to_owned(),
            }))
            .await?;
        match payload {
            v1::server_frame::Payload::Cancelled(response) => Ok(response.accepted),
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Reads one scoped ingestion job.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or scope failure.
    pub async fn ingestion_job(
        &self,
        tenant_id: &str,
        library_id: &str,
        job_id: &str,
    ) -> Result<IngestionJobStatus, ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::GetIngestionJob(
                v1::IngestionJobRequest {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                    job_id: job_id.to_owned(),
                },
            ))
            .await?;
        match payload {
            v1::server_frame::Payload::IngestionJob(job) => {
                let completed = job.state == v1::JobState::Completed as i32;
                if (completed && job.error.is_some())
                    || (!completed && job.coverage_detail.is_some())
                {
                    return Err(ClientError::UnexpectedResponse);
                }
                Ok(IngestionJobStatus {
                    job_id: job.job_id,
                    document_id: job.document_id,
                    state: match v1::JobState::try_from(job.state)
                        .unwrap_or(v1::JobState::Unspecified)
                    {
                        v1::JobState::Pending => IngestionState::Pending,
                        v1::JobState::Running => IngestionState::Running,
                        v1::JobState::Completed => IngestionState::Completed,
                        v1::JobState::Failed => IngestionState::Failed,
                        v1::JobState::Cancelled => IngestionState::Cancelled,
                        v1::JobState::Skipped => IngestionState::Skipped,
                        v1::JobState::Unspecified => return Err(ClientError::UnexpectedResponse),
                    },
                    completed_units: job
                        .progress
                        .as_ref()
                        .map_or(0, |progress| progress.completed_units),
                    detail: if completed {
                        job.coverage_detail
                    } else {
                        job.error.map(|error| error.message)
                    },
                    invalid_facet_counts: job
                        .invalid_facet_counts
                        .into_iter()
                        .map(|count| (count.key, count.count))
                        .collect(),
                })
            }
            _ => Err(ClientError::UnexpectedResponse),
        }
    }

    /// Reads a finite, scoped snapshot of current worker events.
    ///
    /// # Errors
    ///
    /// Returns a typed transport, authentication, or scope failure.
    pub async fn events_snapshot(
        &self,
        tenant_id: &str,
        library_id: &str,
    ) -> Result<Vec<WorkerProgressEvent>, ClientError> {
        let payloads = self
            .request(
                v1::client_frame::Payload::Events(v1::EventSubscription {
                    session: Some(self.session.clone()),
                    scope: Some(v1::ResourceScope {
                        tenant_id: tenant_id.to_owned(),
                        library_id: library_id.to_owned(),
                    }),
                }),
                DeadlineKind::Stream,
            )
            .await?;
        Ok(payloads
            .into_iter()
            .filter_map(|payload| match payload {
                v1::server_frame::Payload::WorkerEvent(v1::WorkerEvent {
                    payload: Some(v1::worker_event::Payload::Progress(progress)),
                }) => Some(WorkerProgressEvent {
                    operation_id: progress.operation_id,
                    phase: progress.phase,
                }),
                _ => None,
            })
            .collect())
    }

    /// Requests graceful worker shutdown.
    ///
    /// # Errors
    ///
    /// Returns a typed transport or remote protocol failure.
    pub async fn shutdown(&self, grace: Duration) -> Result<(), ClientError> {
        let payload = self
            .unary(v1::client_frame::Payload::Shutdown(v1::ShutdownRequest {
                session: Some(self.session.clone()),
                grace_period_ms: u64::try_from(grace.as_millis()).unwrap_or(u64::MAX),
            }))
            .await?;
        if matches!(
            &payload,
            v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse { draining: true, .. })
        ) {
            return Ok(());
        }
        if let v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse {
            draining: false,
            remaining_clients,
        }) = payload
        {
            return Err(ClientError::ShutdownBlocked { remaining_clients });
        }
        Err(ClientError::UnexpectedResponse)
    }

    pub(crate) async fn unary(
        &self,
        payload: v1::client_frame::Payload,
    ) -> Result<v1::server_frame::Payload, ClientError> {
        let mut responses = self.request(payload, DeadlineKind::Request).await?;
        if responses.len() == 1 {
            return Ok(responses.remove(0));
        }
        Err(ClientError::UnexpectedResponse)
    }

    pub(crate) async fn request(
        &self,
        payload: v1::client_frame::Payload,
        deadline_kind: DeadlineKind,
    ) -> Result<Vec<v1::server_frame::Payload>, ClientError> {
        let deadline = deadline_after(self.inner.limits().deadline(deadline_kind));
        let correlation_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let cancellation = self.cancellation_for(&payload);
        let (mut receiver, mut pending_request) = self.register(correlation_id, cancellation);
        self.send(correlation_id, payload, deadline).await?;
        self.collect(
            correlation_id,
            &mut receiver,
            deadline,
            &mut pending_request,
        )
        .await
    }

    fn cancellation_for(&self, payload: &v1::client_frame::Payload) -> Option<PendingCancellation> {
        let request_id = match payload {
            v1::client_frame::Payload::Query(request) => &request.request_id,
            v1::client_frame::Payload::KnowledgeSearch(request) => &request.request_id,
            v1::client_frame::Payload::CorpusThemes(request)
            | v1::client_frame::Payload::TypedCorpusThemes(request) => &request.request_id,
            v1::client_frame::Payload::TextEmbeddings(request) => &request.request_id,
            v1::client_frame::Payload::PhotoVectors(request) => &request.request_id,
            _ => return None,
        };
        Some(PendingCancellation {
            session: self.session.clone(),
            request_id: request_id.clone(),
        })
    }

    /// Sends one request and invokes `on_payload` for each response frame as it
    /// arrives. Terminal stream frames retain the existing error/completion
    /// behavior of `request`.
    pub(crate) async fn request_stream(
        &self,
        payload: v1::client_frame::Payload,
        deadline_kind: DeadlineKind,
        on_payload: impl FnMut(v1::server_frame::Payload) -> Result<(), ClientError>,
    ) -> Result<(), ClientError> {
        let deadline = deadline_after(self.inner.limits().deadline(deadline_kind));
        let correlation_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let cancellation = self.cancellation_for(&payload);
        let (mut receiver, mut pending_request) = self.register(correlation_id, cancellation);
        self.send(correlation_id, payload, deadline).await?;
        self.collect_stream(
            correlation_id,
            &mut receiver,
            deadline,
            &mut pending_request,
            on_payload,
        )
        .await
    }

    pub(crate) fn register(
        &self,
        correlation_id: u64,
        cancellation: Option<PendingCancellation>,
    ) -> (mpsc::Receiver<v1::ServerFrame>, PendingRequest) {
        const RESPONSE_BUFFER_FRAMES: usize = 16;
        let (sender, receiver) = mpsc::channel(RESPONSE_BUFFER_FRAMES);
        let completed = Arc::new(AtomicBool::new(false));
        self.inner
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                correlation_id,
                PendingResponse {
                    sender,
                    completed: Arc::clone(&completed),
                },
            );
        (
            receiver,
            PendingRequest {
                inner: Arc::clone(&self.inner),
                correlation_id,
                cancellation,
                completed,
            },
        )
    }

    pub(crate) async fn send(
        &self,
        correlation_id: u64,
        payload: v1::client_frame::Payload,
        deadline: tokio::time::Instant,
    ) -> Result<(), ClientError> {
        let frame = v1::ClientFrame {
            correlation_id,
            payload: Some(payload),
        };
        let write = async {
            let mut writer = self.inner.writer.lock().await;
            write_frame(
                &mut *writer,
                &frame,
                self.inner.limits().max_message_bytes(),
            )
            .await
        };
        let result = tokio::select! {
            () = self.inner.close.cancelled() => Err(ClientError::Disconnected),
            result = tokio::time::timeout_at(deadline, write) => match result {
                Ok(result) => result.map_err(ClientError::from),
                Err(_) => Err(ClientError::Remote {
                    code: v1::ErrorCode::DeadlineExceeded,
                    message: "worker request deadline exceeded while writing".to_owned(),
                }),
            },
        };
        if result.is_err() {
            self.remove_pending(correlation_id);
            self.inner.close.cancel();
        }
        result
    }

    pub(crate) async fn send_ingestion_chunk(
        &self,
        correlation_id: u64,
        scope: Option<v1::ResourceScope>,
        request_id: String,
        chunk: v1::FileContentChunk,
        deadline: tokio::time::Instant,
    ) -> Result<(), ClientError> {
        self.send(
            correlation_id,
            v1::client_frame::Payload::Ingestion(v1::IngestionRequest {
                session: Some(self.session.clone()),
                scope,
                request_id,
                payload: Some(v1::ingestion_request::Payload::Chunk(chunk)),
            }),
            deadline,
        )
        .await
    }

    pub(crate) async fn collect(
        &self,
        correlation_id: u64,
        receiver: &mut mpsc::Receiver<v1::ServerFrame>,
        deadline: tokio::time::Instant,
        pending_request: &mut PendingRequest,
    ) -> Result<Vec<v1::server_frame::Payload>, ClientError> {
        let mut payloads = Vec::new();
        self.collect_stream(
            correlation_id,
            receiver,
            deadline,
            pending_request,
            |payload| {
                payloads.push(payload);
                Ok(())
            },
        )
        .await?;
        Ok(payloads)
    }

    async fn collect_stream(
        &self,
        correlation_id: u64,
        receiver: &mut mpsc::Receiver<v1::ServerFrame>,
        deadline: tokio::time::Instant,
        pending_request: &mut PendingRequest,
        mut on_payload: impl FnMut(v1::server_frame::Payload) -> Result<(), ClientError>,
    ) -> Result<(), ClientError> {
        let mut budget = StreamBudget::new(self.inner.limits().max_stream_bytes());
        loop {
            let frame = tokio::select! {
                () = self.inner.close.cancelled() => {
                    self.remove_pending(correlation_id);
                    return Err(ClientError::Disconnected);
                }
                result = tokio::time::timeout_at(deadline, receiver.recv()) => match result {
                    Ok(Some(frame)) => frame,
                    Ok(None) => break,
                    Err(_) => {
                        self.remove_pending(correlation_id);
                        return Err(ClientError::Remote {
                            code: v1::ErrorCode::DeadlineExceeded,
                            message: "worker response deadline exceeded".to_owned(),
                        });
                    }
                },
            };
            if !matches!(
                &frame.payload,
                Some(v1::server_frame::Payload::StreamEnd(_) | v1::server_frame::Payload::Error(_))
            ) && budget
                .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
                .is_err()
            {
                self.remove_pending(correlation_id);
                self.inner.close.cancel();
                return Err(ClientError::Remote {
                    code: v1::ErrorCode::LimitExceeded,
                    message: "worker response stream exceeded its negotiated limit".to_owned(),
                });
            }
            match frame.payload {
                Some(v1::server_frame::Payload::StreamEnd(_)) => {
                    self.remove_pending(correlation_id);
                    pending_request.completed();
                    return Ok(());
                }
                Some(v1::server_frame::Payload::Error(error)) => {
                    self.remove_pending(correlation_id);
                    pending_request.completed();
                    return Err(map_remote_error(error));
                }
                Some(payload) => {
                    if let Err(error) = on_payload(payload) {
                        self.remove_pending(correlation_id);
                        return Err(error);
                    }
                }
                None => {}
            }
        }

        self.remove_pending(correlation_id);
        Err(ClientError::Disconnected)
    }

    pub(crate) fn remove_pending(&self, correlation_id: u64) {
        self.inner
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&correlation_id);
    }
}

pub(crate) fn deadline_after(duration: Duration) -> tokio::time::Instant {
    let now = tokio::time::Instant::now();
    now.checked_add(duration).unwrap_or(now)
}

pub(crate) fn spawn_best_effort_cancellation(
    inner: Arc<ClientInner>,
    cancellation: PendingCancellation,
) {
    if inner.close.is_cancelled() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    drop(runtime.spawn(async move {
        let correlation_id = inner.next_id.fetch_add(1, Ordering::Relaxed);
        let frame = v1::ClientFrame {
            correlation_id,
            payload: Some(v1::client_frame::Payload::Cancel(v1::CancelRequest {
                session: Some(cancellation.session),
                request_id: cancellation.request_id,
            })),
        };
        let deadline = deadline_after(inner.limits().deadline(DeadlineKind::Request));
        let write = async {
            let mut writer = inner.writer.lock().await;
            write_frame(&mut *writer, &frame, inner.limits().max_message_bytes()).await
        };
        tokio::select! {
            () = inner.close.cancelled() => {}
            _ = tokio::time::timeout_at(deadline, write) => {}
        }
    }));
}

pub(crate) fn map_remote_error(error: v1::ProtocolError) -> ClientError {
    let code = v1::ErrorCode::try_from(error.code).unwrap_or(v1::ErrorCode::Internal);
    match code {
        v1::ErrorCode::Unauthenticated => ClientError::Unauthenticated,
        v1::ErrorCode::ClientUpdateRequired | v1::ErrorCode::WorkerUpdateRequired => {
            ClientError::Incompatible {
                code,
                message: error.message,
            }
        }
        _ => ClientError::Remote {
            code,
            message: error.message,
        },
    }
}

pub(crate) fn all_capabilities() -> Vec<i32> {
    [
        v1::Capability::Ingestion,
        v1::Capability::Query,
        v1::Capability::Events,
        v1::Capability::Cancellation,
        v1::Capability::GracefulShutdown,
        v1::Capability::KnowledgeSearch,
        v1::Capability::CorpusThemes,
        v1::Capability::TypedCorpusThemes,
        v1::Capability::StructuredFacetFilters,
        v1::Capability::MultiVectorLabelling,
        v1::Capability::ExampleVectorLabelling,
        v1::Capability::LexicalLabelling,
        v1::Capability::TextEmbeddings,
        v1::Capability::PhotoVectors,
    ]
    .into_iter()
    .map(i32::from)
    .collect()
}

pub(crate) struct TextEmbeddingBackend {
    pub(crate) model: String,
    pub(crate) queries: Arc<dyn ingestion::EmbeddingProvider>,
    pub(crate) passages: Arc<dyn ingestion::EmbeddingProvider>,
}

impl TextEmbeddingBackend {
    pub(crate) fn embed(
        &self,
        request: v1::TextEmbeddingRequest,
        cancellation: &CancellationToken,
    ) -> Result<v1::TextEmbeddingResponse, v1::ProtocolError> {
        if request.inputs.len() > 32
            || request
                .inputs
                .iter()
                .any(|text| text.is_empty() || text.len() > 8192)
        {
            return Err(protocol_error(
                v1::ErrorCode::LimitExceeded,
                "text embedding batch exceeds its limits",
            ));
        }
        if !request.inputs.is_empty() && request.expected_model != self.model {
            return Err(protocol_error(
                v1::ErrorCode::InvalidRequest,
                "the active embedding model changed",
            ));
        }
        let provider = if request.query {
            &self.queries
        } else {
            &self.passages
        };
        let vectors = if request.inputs.is_empty() {
            Vec::new()
        } else {
            provider.embed(&request.inputs, cancellation).map_err(|_| {
                if cancellation.is_cancelled() {
                    protocol_error(v1::ErrorCode::Cancelled, "text embedding cancelled")
                } else {
                    protocol_error(
                        v1::ErrorCode::Internal,
                        "the local model could not embed the text",
                    )
                }
            })?
        };
        Ok(v1::TextEmbeddingResponse {
            model: self.model.clone(),
            vectors: vectors
                .into_iter()
                .map(|values| v1::TextEmbeddingVector { values })
                .collect(),
        })
    }
}
