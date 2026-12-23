use super::*;

pub(crate) fn cancel_connection_work(connection: &ConnectionState) {
    connection.disconnected.cancel();
    connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain()
        .for_each(|(_, token)| token.cancel());
}

pub(crate) fn register_cancellation(
    connection: &ConnectionState,
    request_id: &str,
) -> Option<CancellationToken> {
    let mut cancellations = connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cancellations.contains_key(request_id) {
        return None;
    }
    let cancellation = CancellationToken::new();
    cancellations.insert(request_id.to_owned(), cancellation.clone());
    Some(cancellation)
}

pub(crate) fn discard_pending_ingestion(
    connection: &ConnectionState,
    pending: Option<&PendingIngestion>,
) {
    let Some(pending) = pending else {
        return;
    };
    pending.stream_finished.cancel();
    connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&pending.request_id);
}

pub(crate) async fn expire_pending_ingestion(expiration: PendingIngestionExpiration) {
    let PendingIngestionExpiration {
        correlation_id,
        request_id,
        deadline,
        cancellation,
        stream_finished,
        state,
        connection,
        writer,
    } = expiration;
    enum Expiration {
        Cancelled,
        Deadline,
    }

    let expiration = tokio::select! {
        biased;
        () = connection.disconnected.cancelled() => return,
        () = stream_finished.cancelled() => return,
        () = cancellation.cancelled() => Expiration::Cancelled,
        () = tokio::time::sleep_until(deadline) => Expiration::Deadline,
    };
    let removed = {
        let mut ingestions = connection.ingestions.lock().await;
        if ingestions
            .get(&correlation_id)
            .is_some_and(|pending| pending.request_id == request_id)
        {
            ingestions.remove(&correlation_id)
        } else {
            None
        }
    };
    if removed.is_none() {
        return;
    }
    connection
        .cancellations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&request_id);
    let (code, message) = match expiration {
        Expiration::Cancelled => (v1::ErrorCode::Cancelled, "ingestion cancelled"),
        Expiration::Deadline => (
            v1::ErrorCode::DeadlineExceeded,
            "ingestion stream deadline exceeded",
        ),
    };
    send_error(
        &writer,
        correlation_id,
        protocol_error(code, message),
        state.config.limits,
    )
    .await;
}

pub(crate) async fn complete_ingestion(
    mut pending: PendingIngestion,
    correlation_id: u64,
    state: Arc<RuntimeState>,
    connection: Arc<ConnectionState>,
    writer: Arc<ConnectionWriter>,
) {
    struct AtomicGuard(Arc<RuntimeState>);
    impl Drop for AtomicGuard {
        fn drop(&mut self) {
            self.0.active_atomic.fetch_sub(1, Ordering::AcqRel);
            self.0.atomic_finished.notify_waiters();
        }
    }
    let _guard = AtomicGuard(Arc::clone(&state));
    struct CancellationGuard {
        connection: Arc<ConnectionState>,
        request_id: String,
    }
    impl Drop for CancellationGuard {
        fn drop(&mut self) {
            self.connection
                .cancellations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&self.request_id);
        }
    }
    let _cancellation_guard = CancellationGuard {
        connection: Arc::clone(&connection),
        request_id: pending.request_id.clone(),
    };
    let response_deadline = pending.deadline;
    let response_cancellation = pending.cancellation.clone();

    if pending.budget.consumed() != pending.start.expected_content_bytes {
        send_error(
            &writer,
            correlation_id,
            protocol_error(
                v1::ErrorCode::InvalidRequest,
                "content length does not match declaration",
            ),
            state.config.limits,
        )
        .await;
        return;
    }
    if let Some(digest) = pending.digest.take() {
        let actual = digest.finalize();
        if pending.start.expected_sha256.is_empty() {
            if !cfg!(feature = "experimental-pdf-render")
                || !pending.start.pdf_images_consented
                || pending.start.media_type != "application/pdf"
                || pending.start.expected_content_bytes > state.config.limits.max_stream_bytes()
            {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::InvalidRequest,
                        "PDF spool requires a declared SHA-256 digest",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            }
            pending.start.expected_sha256 = actual.to_vec();
        } else if actual.as_slice() != pending.start.expected_sha256 {
            send_error(
                &writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::InvalidRequest,
                    "PDF SHA-256 does not match declaration",
                ),
                state.config.limits,
            )
            .await;
            return;
        }
    }
    tokio::select! {
        () = connection.disconnected.cancelled() => return,
        () = tokio::time::sleep_until(pending.deadline) => {
            send_error(
                &writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::DeadlineExceeded,
                    "ingestion stream deadline exceeded",
                ),
                state.config.limits,
            ).await;
            return;
        }
        () = pending.cancellation.cancelled() => {
            send_error(
                &writer,
                correlation_id,
                protocol_error(v1::ErrorCode::Cancelled, "ingestion cancelled"),
                state.config.limits,
            ).await;
            return;
        }
        () = tokio::time::sleep(state.config.atomic_ingestion_delay) => {}
    }
    #[cfg(feature = "experimental-large-pdf")]
    let mut pdf_text = None;
    let content = match pending.content {
        PendingContent::Memory(content) => content,
        PendingContent::PdfSpool(file) => {
            #[cfg(feature = "experimental-large-pdf")]
            {
                if state.ingestion_backend.is_none() {
                    send_error(
                        &writer,
                        correlation_id,
                        protocol_error(
                            v1::ErrorCode::LimitExceeded,
                            "large PDF text indexing backend is unavailable",
                        ),
                        state.config.limits,
                    )
                    .await;
                    return;
                }
                let converted = pdf_text_child::convert_spool_in_worker(
                    file,
                    state.config.pdf_child_executable.as_deref(),
                    &pending.start.expected_sha256,
                    pending.start.pdf_images_consented,
                    &pending.cancellation,
                    pending.deadline,
                    &connection.disconnected,
                )
                .await;
                match converted {
                    Ok(pdf) => {
                        pdf_text = Some(pdf);
                        Vec::new()
                    }
                    Err(error) => {
                        send_error(
                            &writer,
                            correlation_id,
                            protocol_error(
                                v1::ErrorCode::Internal,
                                format!("large PDF text conversion failed: {error}"),
                            ),
                            state.config.limits,
                        )
                        .await;
                        return;
                    }
                }
            }
            #[cfg(not(feature = "experimental-large-pdf"))]
            {
                drop(file);
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::LimitExceeded,
                        "large PDF conversion is not yet available",
                    ),
                    state.config.limits,
                )
                .await;
                return;
            }
        }
    };
    let document_id = pending.start.document_id;
    let metadata = pending
        .start
        .metadata
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect::<BTreeMap<_, _>>();
    if let Some(backend) = &state.ingestion_backend {
        let input = WorkerIngestionInput {
            job_id: pending.request_id,
            tenant_id: pending.scope.tenant_id,
            library_id: pending.scope.library_id,
            document_id,
            media_type: pending.start.media_type,
            pdf_images_consented: pending.start.pdf_images_consented,
            metadata,
            content,
            #[cfg(feature = "experimental-large-pdf")]
            pdf_text,
        };
        let job_id = match backend.enqueue(input, pending.cancellation) {
            Ok(job_id) => job_id,
            Err(error) => {
                send_error(
                    &writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Internal, &error),
                    state.config.limits,
                )
                .await;
                return;
            }
        };
        send_payload_until(
            &writer,
            correlation_id,
            v1::server_frame::Payload::IngestionAccepted(v1::IngestionAccepted { job_id }),
            state.config.limits,
            response_deadline,
            Some(&response_cancellation),
        )
        .await;
        return;
    }
    state
        .documents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(Arc::new(Document {
            tenant_id: pending.scope.tenant_id.clone(),
            library_id: pending.scope.library_id.clone(),
            document_id: document_id.clone(),
            metadata,
            content,
        }));
    let job_id = format!("job-{}", state.next_job.fetch_add(1, Ordering::Relaxed));
    {
        let mut jobs = state
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::make_mut(&mut *jobs).insert(
            job_id.clone(),
            Arc::new(Job {
                tenant_id: pending.scope.tenant_id,
                library_id: pending.scope.library_id,
                document_id,
            }),
        );
    }
    send_payload_until(
        &writer,
        correlation_id,
        v1::server_frame::Payload::IngestionAccepted(v1::IngestionAccepted { job_id }),
        state.config.limits,
        response_deadline,
        Some(&response_cancellation),
    )
    .await;
}

pub(crate) async fn send_query_results(
    writer: &ConnectionWriter,
    correlation_id: u64,
    frames: Vec<v1::ServerFrame>,
    cancellation: CancellationToken,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    test_write_delay: Duration,
) {
    let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    for frame in frames {
        if tokio::time::Instant::now() >= deadline {
            send_error(
                writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::DeadlineExceeded,
                    "query stream deadline exceeded",
                ),
                limits,
            )
            .await;
            return;
        }

        tokio::select! {
            () = writer.disconnected.cancelled() => return,
            () = tokio::time::sleep_until(deadline) => {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::DeadlineExceeded,
                        "query stream deadline exceeded",
                    ),
                    limits,
                ).await;
                return;
            }
            () = cancellation.cancelled() => {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                    limits,
                ).await;
                return;
            }
            () = tokio::time::sleep(Duration::from_millis(2)) => {}
        }
        if !send_bounded_stream_frame(
            writer,
            &frame,
            &mut budget,
            limits,
            deadline,
            Some(&cancellation),
            test_write_delay,
        )
        .await
        {
            if cancellation.is_cancelled() {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                    limits,
                )
                .await;
            } else if tokio::time::Instant::now() >= deadline {
                send_error(
                    writer,
                    correlation_id,
                    protocol_error(
                        v1::ErrorCode::DeadlineExceeded,
                        "query stream deadline exceeded",
                    ),
                    limits,
                )
                .await;
            }
            return;
        }
    }

    let completed = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
            payload: Some(v1::query_event::Payload::Completed(v1::QueryCompleted {
                result_count: count,
            })),
        })),
    };
    if !send_bounded_stream_frame(
        writer,
        &completed,
        &mut budget,
        limits,
        deadline,
        Some(&cancellation),
        Duration::ZERO,
    )
    .await
    {
        if cancellation.is_cancelled() {
            send_error(
                writer,
                correlation_id,
                protocol_error(v1::ErrorCode::Cancelled, "query cancelled"),
                limits,
            )
            .await;
        } else if tokio::time::Instant::now() >= deadline {
            send_error(
                writer,
                correlation_id,
                protocol_error(
                    v1::ErrorCode::DeadlineExceeded,
                    "query stream deadline exceeded",
                ),
                limits,
            )
            .await;
        }
        return;
    }
    let end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    let _ = send_frame_until(writer, &end, limits, deadline, None, Duration::ZERO).await;
}
