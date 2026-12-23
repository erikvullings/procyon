use super::*;

pub(crate) async fn handle_frame(
    frame: v1::ClientFrame,
    state: Arc<RuntimeState>,
    connection: Arc<ConnectionState>,
    writer: Arc<ConnectionWriter>,
    request_permit: Option<OwnedSemaphorePermit>,
    request_registration: RequestRegistration,
) {
    let mut request_permit = request_permit;
    let correlation_id = frame.correlation_id;
    let payload = match frame.payload {
        Some(v1::client_frame::Payload::Negotiate(request)) => {
            // Knowledge retrieval is advertised only when this worker actually
            // composes a knowledge backend, so a client can distinguish "this
            // build cannot search knowledge" from "this search found nothing".
            let mut capabilities = vec![
                v1::Capability::Ingestion,
                v1::Capability::Query,
                v1::Capability::Events,
                v1::Capability::Cancellation,
                v1::Capability::GracefulShutdown,
            ];
            if state.knowledge_backend.is_some() {
                capabilities.push(v1::Capability::KnowledgeSearch);
            }
            if state.text_embedding_backend.is_some() {
                capabilities.push(v1::Capability::TextEmbeddings);
            }
            if state.corpus_theme_backend.is_some() {
                capabilities.push(v1::Capability::CorpusThemes);
            }
            if state.photo_backend.is_some() {
                capabilities.push(v1::Capability::PhotoVectors);
            }
            match Negotiator::new(state.config.versions, capabilities, state.config.limits)
                .negotiate(&request)
            {
                Ok(response) => {
                    connection.negotiated.store(true, Ordering::Release);
                    v1::server_frame::Payload::Negotiated(response)
                }
                Err(error) => {
                    send_error(
                        &writer,
                        correlation_id,
                        negotiation_error(error),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::OpenSession(request)) => {
            if !connection.negotiated.load(Ordering::Acquire) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::InvalidRequest,
                        "protocol negotiation is required",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            }
            if !secret_matches(&state.config.secret, &request.authentication_token) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "authentication rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let session_gate = state
                .session_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.draining.load(Ordering::Acquire) || connection.disconnected.is_cancelled() {
                drop(session_gate);
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "worker is draining"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let id = state.next_session.fetch_add(1, Ordering::Relaxed);
            let session_id = format!("session-{id}");
            let token = LaunchSecret::generate().as_bytes().to_vec();
            let expires_at = state
                .config
                .session_lifetime
                .and_then(|lifetime| tokio::time::Instant::now().checked_add(lifetime));
            let mut session = connection
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if session.is_none() {
                state
                    .authenticated_connections
                    .fetch_add(1, Ordering::AcqRel);
            }
            *session = Some(AuthenticatedSession {
                session_id: session_id.clone(),
                token: token.clone(),
                expires_at,
            });
            drop(session);
            connection.authenticated.store(true, Ordering::Release);
            drop(session_gate);
            v1::server_frame::Payload::SessionOpened(v1::OpenSessionResponse {
                session_id,
                session_token: token,
                expires_at_unix_ms: state.config.session_lifetime.map_or(0, |lifetime| {
                    now_millis()
                        .saturating_add(u64::try_from(lifetime.as_millis()).unwrap_or(u64::MAX))
                }),
            })
        }
        Some(v1::client_frame::Payload::Health(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            v1::server_frame::Payload::Health(v1::HealthResponse {
                status: if state.draining.load(Ordering::Acquire) {
                    v1::HealthStatus::Draining.into()
                } else {
                    v1::HealthStatus::Serving.into()
                },
                detail: String::new(),
                protocol_version: 1,
                active_requests: u32::try_from(
                    state.config.limits.max_concurrent_requests()
                        - state.concurrency.available_permits(),
                )
                .unwrap_or(u32::MAX),
            })
        }
        Some(v1::client_frame::Payload::Shutdown(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let session_gate = state
                .session_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let connected_clients = state.authenticated_connections.load(Ordering::Acquire);
            if connected_clients > 1 {
                drop(session_gate);
                send_payload(
                    &writer,
                    correlation_id,
                    v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse {
                        draining: false,
                        remaining_clients: u32::try_from(connected_clients - 1).unwrap_or(u32::MAX),
                    }),
                    state.config.limits,
                )
                .await;
                return;
            }
            state.draining.store(true, Ordering::Release);
            drop(session_gate);
            let payload = v1::server_frame::Payload::ShutdownStarted(v1::ShutdownResponse {
                draining: true,
                remaining_clients: 0,
            });
            send_payload(&writer, correlation_id, payload, state.config.limits).await;
            let requested = Duration::from_millis(request.grace_period_ms);
            let grace = requested.min(
                state
                    .config
                    .limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Shutdown),
            );
            tokio::spawn(async move {
                let wait_for_atomic = async {
                    loop {
                        let finished = state.atomic_finished.notified();
                        if state.active_atomic.load(Ordering::Acquire) == 0 {
                            break;
                        }
                        finished.await;
                    }
                };
                let _ = tokio::time::timeout(grace, wait_for_atomic).await;
                state.shutdown.cancel();
            });
            return;
        }
        Some(v1::client_frame::Payload::Ingestion(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if state.draining.load(Ordering::Acquire) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "worker is draining"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(error) = validate_ingestion_with_limits(&request, state.config.limits) {
                if matches!(
                    &request.payload,
                    Some(v1::ingestion_request::Payload::Chunk(_))
                ) {
                    let pending = connection.ingestions.lock().await.remove(&correlation_id);
                    discard_pending_ingestion(&connection, pending.as_ref());
                }
                send_error(
                    &writer,
                    correlation_id,
                    request_validation_error(error),
                    state.config.limits,
                )
                .await;
                return;
            }
            match request.payload {
                Some(v1::ingestion_request::Payload::Start(start)) => {
                    if connection
                        .ingestions
                        .lock()
                        .await
                        .contains_key(&correlation_id)
                    {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion already started",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    let Some(scope) = request.scope else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    if start.expected_content_bytes
                        > state.config.limits.max_ingestion_bytes(&start.media_type)
                    {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::LimitExceeded,
                                "declared content exceeds stream limit",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    if start.pdf_images_consented && start.media_type != "application/pdf" {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "PDF image consent requires PDF content",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    let Ok(permit) = Arc::clone(&state.concurrency).try_acquire_owned() else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::LimitExceeded,
                                "concurrent request limit reached",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    let (content, pdf_spool_permit) = if start.expected_content_bytes
                        > state.config.limits.max_stream_bytes()
                        || (cfg!(feature = "experimental-pdf-render")
                            && start.media_type == "application/pdf"
                            && start.pdf_images_consented)
                    {
                        let Ok(spool_permit) =
                            Arc::clone(&state.pdf_spool_concurrency).try_acquire_owned()
                        else {
                            send_error(
                                &writer,
                                correlation_id,
                                protocol_error(
                                    v1::ErrorCode::LimitExceeded,
                                    "PDF spool is occupied",
                                ),
                                state.config.limits,
                            )
                            .await;
                            return;
                        };
                        let file = match tempfile::tempfile() {
                            Ok(file) => file,
                            Err(error) => {
                                send_error(
                                    &writer,
                                    correlation_id,
                                    protocol_error(
                                        v1::ErrorCode::Internal,
                                        format!("PDF spool creation failed: {error}"),
                                    ),
                                    state.config.limits,
                                )
                                .await;
                                return;
                            }
                        };
                        (
                            PendingContent::PdfSpool(tokio::fs::File::from_std(file)),
                            Some(spool_permit),
                        )
                    } else {
                        (PendingContent::Memory(Vec::new()), None)
                    };
                    let Some(cancellation) =
                        register_cancellation(&connection, &request.request_id)
                    else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "request identifier is already active",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    let stream_finished = CancellationToken::new();
                    let request_id = request.request_id;
                    let ingestion_timeout = state.config.effective_ingestion_timeout();
                    let deadline = deadline_after(ingestion_timeout);
                    let budget = StreamBudget::new(
                        state.config.limits.max_ingestion_bytes(&start.media_type),
                    );
                    let digest = (!start.expected_sha256.is_empty()
                        || matches!(content, PendingContent::PdfSpool(_)))
                    .then(Sha256::new);
                    connection.ingestions.lock().await.insert(
                        correlation_id,
                        PendingIngestion {
                            request_id: request_id.clone(),
                            scope,
                            start,
                            content,
                            budget,
                            digest,
                            next_sequence: 0,
                            deadline,
                            cancellation: cancellation.clone(),
                            stream_finished: stream_finished.clone(),
                            _permit: permit,
                            _pdf_spool_permit: pdf_spool_permit,
                        },
                    );
                    tokio::spawn(expire_pending_ingestion(PendingIngestionExpiration {
                        correlation_id,
                        request_id,
                        deadline,
                        cancellation,
                        stream_finished,
                        state: Arc::clone(&state),
                        connection: Arc::clone(&connection),
                        writer: Arc::clone(&writer),
                    }));
                    return;
                }
                Some(v1::ingestion_request::Payload::Chunk(chunk)) => {
                    let mut ingestions = connection.ingestions.lock().await;
                    let Some(pending) = ingestions.get_mut(&correlation_id) else {
                        drop(ingestions);
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::InvalidRequest, "ingestion has no start"),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    if request.request_id != pending.request_id {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion request identifier changed",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    let scope_matches = request.scope.as_ref().is_some_and(|scope| {
                        scope.tenant_id == pending.scope.tenant_id
                            && scope.library_id == pending.scope.library_id
                    });
                    let next_sequence = pending.next_sequence.checked_add(1);
                    if !scope_matches
                        || chunk.sequence != pending.next_sequence
                        || next_sequence.is_none()
                    {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion chunk sequence or scope changed",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    if pending
                        .budget
                        .consume(u64::try_from(chunk.content.len()).unwrap_or(u64::MAX))
                        .is_err()
                    {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::LimitExceeded,
                                "ingestion stream limit exceeded",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    pending.next_sequence = next_sequence.unwrap_or(pending.next_sequence);
                    if let Some(digest) = &mut pending.digest {
                        digest.update(&chunk.content);
                    }
                    let write_result = match &mut pending.content {
                        PendingContent::Memory(content) => {
                            content.extend_from_slice(&chunk.content);
                            Ok(())
                        }
                        PendingContent::PdfSpool(file) => file.write_all(&chunk.content).await,
                    };
                    if let Err(error) = write_result {
                        let pending = ingestions.remove(&correlation_id);
                        drop(ingestions);
                        discard_pending_ingestion(&connection, pending.as_ref());
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::Internal,
                                format!("PDF spool write failed: {error}"),
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    if !chunk.end_of_stream {
                        return;
                    }
                    let Some(pending) = ingestions.remove(&correlation_id) else {
                        return;
                    };
                    pending.stream_finished.cancel();
                    drop(ingestions);
                    state.active_atomic.fetch_add(1, Ordering::AcqRel);
                    tokio::spawn(complete_ingestion(
                        pending,
                        correlation_id,
                        Arc::clone(&state),
                        Arc::clone(&connection),
                        Arc::clone(&writer),
                    ));
                    return;
                }
                None => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "ingestion payload is required",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::Query(request)) => {
            let mut registration_guard =
                matches!(&request_registration, RequestRegistration::Registered(_)).then(|| {
                    RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    }
                });
            let deadline = deadline_after(
                state
                    .config
                    .limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Stream),
            );
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if state.draining.load(Ordering::Acquire) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "worker is draining"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(error) = validate_query(&request) {
                send_error(
                    &writer,
                    correlation_id,
                    request_validation_error(error),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(scope) = request.scope else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                    state.config.limits,
                )
                .await;
                return;
            };
            if connection.disconnected.is_cancelled() {
                return;
            }
            let cancellation = match request_registration {
                RequestRegistration::Registered(cancellation) => cancellation,
                RequestRegistration::Duplicate => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "request identifier is already active",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                RequestRegistration::Unregistered => {
                    let Some(cancellation) =
                        register_cancellation(&connection, &request.request_id)
                    else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "request identifier is already active",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    registration_guard = Some(RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    });
                    cancellation
                }
            };
            let documents = state
                .documents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let query_backend = state.query_backend.clone();
            let query_text = request.query.clone();
            let intent = v1::QueryIntent::try_from(request.intent).expect("validated query intent");
            let concept_query = request.concept_query.map(|query| ConceptFolderQuery {
                vocabulary_id: query.vocabulary_id,
                concept_uris: query.concept_uris,
                root_id: query.root_id,
                workspace_id: query.workspace_id,
                include_unavailable: query.include_unavailable,
                offset: query.offset,
            });
            let maximum_results = request.maximum_results;
            let backend_scope = scope.clone();
            let scan_cancellation = cancellation.clone();
            let scan_disconnected = connection.disconnected.clone();
            let limits = state.config.limits;
            let test_scan_delay = state.config.test_query_scan_delay;
            let prepared = tokio::task::spawn_blocking(move || {
                if let Some(backend) = query_backend {
                    let results = backend
                        .query(
                            WorkerQueryInput {
                                tenant_id: backend_scope.tenant_id,
                                library_id: backend_scope.library_id,
                                query: query_text,
                                intent,
                                concept_query,
                                maximum_results,
                            },
                            &scan_cancellation,
                        )
                        .map_err(|_| StreamPreparationError::Backend)?;
                    return bounded_result_frames(
                        correlation_id,
                        results,
                        &scan_cancellation,
                        &scan_disconnected,
                        limits,
                        deadline,
                    );
                }
                bounded_query_frames(QueryScan {
                    documents,
                    correlation_id,
                    scope,
                    query: query_text,
                    maximum_results,
                    cancellation: scan_cancellation,
                    disconnected: scan_disconnected,
                    limits,
                    deadline,
                    test_scan_delay,
                })
            })
            .await;
            let preparation = match prepared {
                Ok(preparation) => preparation,
                Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "query execution failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            let frames = match preparation {
                Ok(frames) => frames,
                Err(StreamPreparationError::Cancelled) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(StreamPreparationError::Deadline) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::DeadlineExceeded,
                            "query stream deadline exceeded",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(StreamPreparationError::Limit(error)) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::LimitExceeded,
                            format!("query result {error}"),
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(StreamPreparationError::Backend) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "semantic query failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            send_query_results(
                &writer,
                correlation_id,
                frames,
                cancellation,
                state.config.limits,
                deadline,
                state.config.test_query_write_delay,
            )
            .await;
            drop(registration_guard);
            return;
        }
        Some(v1::client_frame::Payload::GetIngestionJob(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(scope) = request.scope else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                    state.config.limits,
                )
                .await;
                return;
            };
            if let Some(backend) = &state.ingestion_backend {
                let job = match backend.job(&scope.tenant_id, &scope.library_id, &request.job_id) {
                    Ok(Some(job)) => job,
                    Ok(None) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "ingestion job was not found",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    Err(error) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::Internal, error),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                };
                let state_value = match job.state {
                    IngestionState::Pending => v1::JobState::Pending,
                    IngestionState::Running => v1::JobState::Running,
                    IngestionState::Completed => v1::JobState::Completed,
                    IngestionState::Failed => v1::JobState::Failed,
                    IngestionState::Cancelled => v1::JobState::Cancelled,
                    IngestionState::Skipped => v1::JobState::Skipped,
                };
                let payload = v1::server_frame::Payload::IngestionJob(v1::IngestionJob {
                    job_id: request.job_id.clone(),
                    document_id: job.document_id,
                    state: state_value.into(),
                    progress: Some(v1::Progress {
                        operation_id: request.job_id,
                        phase: job.phase,
                        completed_units: job.completed,
                        total_units: job.total,
                    }),
                    error: job
                        .error
                        .map(|error| protocol_error(v1::ErrorCode::Internal, error)),
                    coverage_detail: job.coverage_detail,
                });
                send_payload_until(
                    &writer,
                    correlation_id,
                    payload,
                    state.config.limits,
                    deadline_after(
                        state
                            .config
                            .limits
                            .deadline(fm_semantic_protocol::DeadlineKind::Request),
                    ),
                    None,
                )
                .await;
                return;
            }
            let job = state
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&request.job_id)
                .filter(|job| {
                    job.tenant_id == scope.tenant_id && job.library_id == scope.library_id
                })
                .map(|job| (job.document_id.clone(), request.job_id.clone()));
            let Some((document_id, job_id)) = job else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "ingestion job was not found"),
                    state.config.limits,
                )
                .await;
                return;
            };
            v1::server_frame::Payload::IngestionJob(v1::IngestionJob {
                job_id: job_id.clone(),
                document_id,
                state: v1::JobState::Completed.into(),
                progress: Some(v1::Progress {
                    operation_id: job_id,
                    phase: "completed".to_owned(),
                    completed_units: 1,
                    total_units: 1,
                }),
                error: None,
                coverage_detail: None,
            })
        }
        Some(v1::client_frame::Payload::Events(request)) => {
            let deadline = deadline_after(
                state
                    .config
                    .limits
                    .deadline(fm_semantic_protocol::DeadlineKind::Stream),
            );
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(scope) = request.scope else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::InvalidRequest, "scope is required"),
                    state.config.limits,
                )
                .await;
                return;
            };
            let jobs = Arc::clone(
                &state
                    .jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            let event_scan = EventScan {
                jobs,
                correlation_id,
                scope,
                disconnected: connection.disconnected.clone(),
                limits: state.config.limits,
                deadline,
                test_scan_delay: state.config.test_event_scan_delay,
                test_phase_bytes: state.config.test_event_phase_bytes,
            };
            let preparation = tokio::time::timeout_at(
                deadline,
                tokio::task::spawn_blocking(move || bounded_event_frames(event_scan)),
            )
            .await;
            let frames = match preparation {
                Ok(Ok(Ok(frames))) => frames,
                Ok(Ok(Err(StreamPreparationError::Cancelled))) => return,
                Ok(Ok(Err(StreamPreparationError::Deadline))) | Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::DeadlineExceeded,
                            "event stream deadline exceeded",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Ok(Ok(Err(StreamPreparationError::Limit(error)))) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::LimitExceeded, format!("event {error}")),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Ok(Ok(Err(StreamPreparationError::Backend))) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "event snapshot failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Ok(Err(_)) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "event snapshot failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            send_event_snapshot(
                &writer,
                correlation_id,
                frames,
                state.config.limits,
                deadline,
            )
            .await;
            return;
        }
        Some(v1::client_frame::Payload::TextEmbeddings(request)) => {
            let result =
                run_text_embeddings(request, &state, &connection, request_registration).await;
            match result {
                Ok(response) => v1::server_frame::Payload::TextEmbeddings(response),
                Err(error) => {
                    send_error(&writer, correlation_id, error, state.config.limits).await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::PhotoVectors(request)) => {
            let result =
                run_photo_vectors(request, &state, &connection, request_registration).await;
            match result {
                Ok(response) => v1::server_frame::Payload::PhotoVectors(response),
                Err(error) => {
                    send_error(&writer, correlation_id, error, state.config.limits).await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::KnowledgeCapabilities(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let capabilities = state
                .knowledge_backend
                .as_ref()
                .map(|backend| backend.capabilities())
                .unwrap_or(knowledge_retrieval::KnowledgeCapabilities {
                    full_text: false,
                    query_embeddings: false,
                });
            v1::server_frame::Payload::KnowledgeCapabilities(v1::KnowledgeCapabilities {
                full_text: capabilities.full_text,
                query_embeddings: capabilities.query_embeddings,
            })
        }
        Some(v1::client_frame::Payload::KnowledgeSearch(request)) => {
            let registration_guard =
                matches!(&request_registration, RequestRegistration::Registered(_)).then(|| {
                    RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    }
                });
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(error) = validate_knowledge_search(&request) {
                send_error(
                    &writer,
                    correlation_id,
                    request_validation_error(error),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(backend) = state.knowledge_backend.clone() else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::Unavailable,
                        "knowledge retrieval is unavailable",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            };
            let retrieval = match knowledge_ipc::request_from_wire(&request) {
                Ok(retrieval) => retrieval,
                Err(error) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::InvalidRequest, error.to_string()),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            let (cancellation, _registration_guard) = match request_registration {
                RequestRegistration::Registered(cancellation) => (cancellation, registration_guard),
                RequestRegistration::Duplicate => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "request identifier is already active",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                RequestRegistration::Unregistered => {
                    let Some(cancellation) =
                        register_cancellation(&connection, &request.request_id)
                    else {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::InvalidRequest,
                                "request identifier is already active",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    };
                    (
                        cancellation,
                        Some(RequestRegistrationGuard {
                            connection: Arc::clone(&connection),
                            request_id: request.request_id.clone(),
                        }),
                    )
                }
            };
            if cancellation.is_cancelled() {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "knowledge retrieval cancelled"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let disconnected = connection.disconnected.clone();
            let search_cancellation = cancellation.clone();
            let executed = tokio::task::spawn_blocking(move || {
                backend.search(retrieval, &search_cancellation)
            });
            let result = tokio::select! {
                result = executed => result,
                () = disconnected.cancelled() => {
                    cancellation.cancel();
                    return;
                }
            };
            match result {
                Ok(Ok(retrieval)) => match knowledge_ipc::bounded_response_to_wire(
                    &retrieval,
                    knowledge_response_budget(state.config.limits),
                ) {
                    Ok(response) => v1::server_frame::Payload::KnowledgeResult(response),
                    Err(error @ knowledge_ipc::KnowledgeWireError::ResponseTooLarge { .. }) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::LimitExceeded, error.to_string()),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                    Err(error) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(v1::ErrorCode::Internal, error.to_string()),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                },
                Ok(Err(error)) => {
                    send_error(
                        &writer,
                        correlation_id,
                        knowledge_retrieval_error(&error),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "knowledge retrieval failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::CorpusThemes(request)) => {
            let registration_guard =
                matches!(&request_registration, RequestRegistration::Registered(_)).then(|| {
                    RequestRegistrationGuard {
                        connection: Arc::clone(&connection),
                        request_id: request.request_id.clone(),
                    }
                });
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let Some(backend) = state.corpus_theme_backend.clone() else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unavailable, "corpus themes are unavailable"),
                    state.config.limits,
                )
                .await;
                return;
            };
            let Ok(theme_request) = corpus_theme_ipc::decode_request(&request.payload) else {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::InvalidRequest,
                        "corpus theme request is malformed",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            };
            let (cancellation, _registration_guard) = match request_registration {
                RequestRegistration::Registered(cancellation) => (cancellation, registration_guard),
                RequestRegistration::Duplicate | RequestRegistration::Unregistered => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::InvalidRequest,
                            "request identifier is missing or already active",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            if cancellation.is_cancelled() {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "corpus theme operation cancelled"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let disconnected = connection.disconnected.clone();
            let task_cancellation = cancellation.clone();
            let executed = tokio::task::spawn_blocking(move || {
                backend.handle(theme_request, &task_cancellation)
            });
            let result = tokio::select! {
                result = executed => result,
                () = disconnected.cancelled() => {
                    cancellation.cancel();
                    return;
                }
            };
            let response = match result {
                Ok(Ok(response)) => response,
                Ok(Err(error)) => match corpus_theme_ipc::failure_of(error) {
                    Ok(failure) => corpus_theme_ipc::ThemeResponse::Failure(failure),
                    Err(_) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::Cancelled,
                                "corpus theme operation cancelled",
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                },
                Err(_) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::Internal, "corpus theme operation failed"),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            };
            match corpus_theme_ipc::encode_response_bounded(
                response,
                knowledge_response_budget(state.config.limits),
            ) {
                Ok(payload) => {
                    v1::server_frame::Payload::CorpusThemes(v1::CorpusThemesResponse { payload })
                }
                Err(error) => {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(v1::ErrorCode::LimitExceeded, error.to_string()),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
            }
        }
        Some(v1::client_frame::Payload::Cancel(request)) => {
            if !session_matches(&connection, request.session.as_ref()) {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Unauthenticated, "session rejected"),
                    state.config.limits,
                )
                .await;
                return;
            }
            let cancellation = connection
                .cancellations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&request.request_id)
                .cloned();
            let accepted = cancellation.is_some();
            if let Some(cancellation) = cancellation {
                cancellation.cancel();
            }
            send_payload(
                &writer,
                correlation_id,
                v1::server_frame::Payload::Cancelled(v1::CancelResponse { accepted }),
                state.config.limits,
            )
            .await;
            return;
        }
        None => {
            send_error(
                &writer,
                correlation_id,
                protocol_error(v1::ErrorCode::InvalidRequest, "unsupported request"),
                state.config.limits,
            )
            .await;
            return;
        }
    };
    if matches!(
        payload,
        v1::server_frame::Payload::Negotiated(_) | v1::server_frame::Payload::SessionOpened(_)
    ) {
        // A client may start its next handshake the moment it reads this
        // reply, so the slot must already be free by then.
        drop(request_permit.take());
    }
    send_payload(&writer, correlation_id, payload, state.config.limits).await;
    drop(request_permit);
}
