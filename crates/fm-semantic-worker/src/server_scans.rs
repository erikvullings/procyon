use super::*;

pub(crate) struct QueryScan {
    pub(crate) documents: Vec<Arc<Document>>,
    pub(crate) correlation_id: u64,
    pub(crate) scope: v1::ResourceScope,
    pub(crate) query: String,
    pub(crate) maximum_results: u32,
    pub(crate) cancellation: CancellationToken,
    pub(crate) disconnected: CancellationToken,
    pub(crate) limits: ProtocolLimits,
    pub(crate) deadline: tokio::time::Instant,
    pub(crate) test_scan_delay: Duration,
}

pub(crate) fn bounded_result_frames(
    correlation_id: u64,
    results: Vec<SearchResult>,
    cancellation: &CancellationToken,
    disconnected: &CancellationToken,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
) -> Result<Vec<v1::ServerFrame>, StreamPreparationError> {
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    let mut frames = Vec::with_capacity(results.len());
    for result in results {
        check_query_scan_state(cancellation, disconnected, deadline)?;
        let frame = v1::ServerFrame {
            correlation_id,
            payload: Some(v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                payload: Some(v1::query_event::Payload::Result(v1::QueryResult {
                    document_id: result.document_id,
                    score: result.score,
                    metadata: result
                        .metadata
                        .into_iter()
                        .map(|(key, value)| v1::MetadataEntry { key, value })
                        .collect(),
                    excerpt: result.excerpt,
                })),
            })),
        };
        limits
            .check_message_bytes(frame.encoded_len())
            .map_err(StreamPreparationError::Limit)?;
        budget
            .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
            .map_err(StreamPreparationError::Limit)?;
        frames.push(frame);
    }
    Ok(frames)
}

pub(crate) fn bounded_query_frames(
    scan: QueryScan,
) -> Result<Vec<v1::ServerFrame>, StreamPreparationError> {
    let QueryScan {
        documents,
        correlation_id,
        scope,
        query,
        maximum_results,
        cancellation,
        disconnected,
        limits,
        deadline,
        test_scan_delay,
    } = scan;
    let query = query.to_lowercase();
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    let mut frames = Vec::new();
    let maximum_results = usize::try_from(maximum_results).unwrap_or(usize::MAX);
    for document in documents {
        check_query_scan_state(&cancellation, &disconnected, deadline)?;
        if frames.len() >= maximum_results {
            break;
        }
        if document.tenant_id != scope.tenant_id || document.library_id != scope.library_id {
            continue;
        }
        delay_query_scan(test_scan_delay, &cancellation, &disconnected, deadline)?;
        let content = String::from_utf8_lossy(&document.content);
        let matches_query = content.to_lowercase().contains(&query);
        check_query_scan_state(&cancellation, &disconnected, deadline)?;
        if !matches_query {
            continue;
        }
        let frame = v1::ServerFrame {
            correlation_id,
            payload: Some(v1::server_frame::Payload::QueryEvent(v1::QueryEvent {
                payload: Some(v1::query_event::Payload::Result(v1::QueryResult {
                    document_id: document.document_id.clone(),
                    score: 1.0,
                    metadata: document
                        .metadata
                        .iter()
                        .map(|(key, value)| v1::MetadataEntry {
                            key: key.clone(),
                            value: value.clone(),
                        })
                        .collect(),
                    excerpt: content.chars().take(256).collect(),
                })),
            })),
        };
        limits
            .check_message_bytes(frame.encoded_len())
            .map_err(StreamPreparationError::Limit)?;
        budget
            .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
            .map_err(StreamPreparationError::Limit)?;
        frames.push(frame);
    }
    Ok(frames)
}

pub(crate) fn check_query_scan_state(
    cancellation: &CancellationToken,
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    if cancellation.is_cancelled() || disconnected.is_cancelled() {
        return Err(StreamPreparationError::Cancelled);
    }
    if tokio::time::Instant::now() >= deadline {
        return Err(StreamPreparationError::Deadline);
    }
    Ok(())
}

pub(crate) fn delay_query_scan(
    delay: Duration,
    cancellation: &CancellationToken,
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    let delay_deadline = std::time::Instant::now()
        .checked_add(delay)
        .unwrap_or_else(std::time::Instant::now);
    loop {
        check_query_scan_state(cancellation, disconnected, deadline)?;
        let remaining = delay_deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

pub(crate) async fn send_bounded_stream_frame(
    writer: &ConnectionWriter,
    frame: &v1::ServerFrame,
    budget: &mut StreamBudget,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: Option<&CancellationToken>,
    test_write_delay: Duration,
) -> bool {
    if limits.check_message_bytes(frame.encoded_len()).is_err() {
        send_error(
            writer,
            frame.correlation_id,
            protocol_error(
                v1::ErrorCode::LimitExceeded,
                "response message limit exceeded",
            ),
            limits,
        )
        .await;
        return false;
    }
    if budget
        .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
        .is_err()
    {
        send_error(
            writer,
            frame.correlation_id,
            protocol_error(
                v1::ErrorCode::LimitExceeded,
                "response stream limit exceeded",
            ),
            limits,
        )
        .await;
        return false;
    }
    send_frame_until(
        writer,
        frame,
        limits,
        deadline,
        cancellation,
        test_write_delay,
    )
    .await
}

pub(crate) async fn send_event_snapshot(
    writer: &ConnectionWriter,
    correlation_id: u64,
    frames: Vec<v1::ServerFrame>,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
) {
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    for frame in frames {
        if !send_bounded_stream_frame(
            writer,
            &frame,
            &mut budget,
            limits,
            deadline,
            None,
            Duration::ZERO,
        )
        .await
        {
            return;
        }
    }
    let end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    let _ = send_frame_until(writer, &end, limits, deadline, None, Duration::ZERO).await;
}

pub(crate) struct EventScan {
    pub(crate) jobs: Arc<HashMap<String, Arc<Job>>>,
    pub(crate) correlation_id: u64,
    pub(crate) scope: v1::ResourceScope,
    pub(crate) disconnected: CancellationToken,
    pub(crate) limits: ProtocolLimits,
    pub(crate) deadline: tokio::time::Instant,
    pub(crate) test_scan_delay: Duration,
    pub(crate) test_phase_bytes: usize,
}

pub(crate) fn bounded_event_frames(
    scan: EventScan,
) -> Result<Vec<v1::ServerFrame>, StreamPreparationError> {
    let EventScan {
        jobs,
        correlation_id,
        scope,
        disconnected,
        limits,
        deadline,
        test_scan_delay,
        test_phase_bytes,
    } = scan;
    let mut budget = StreamBudget::new(limits.max_stream_bytes());
    let mut frames = Vec::new();
    for (job_id, job) in jobs.iter() {
        check_event_scan_state(&disconnected, deadline)?;
        if job.tenant_id != scope.tenant_id || job.library_id != scope.library_id {
            continue;
        }
        delay_event_scan(test_scan_delay, &disconnected, deadline)?;
        let frame = v1::ServerFrame {
            correlation_id,
            payload: Some(v1::server_frame::Payload::WorkerEvent(v1::WorkerEvent {
                payload: Some(v1::worker_event::Payload::Progress(v1::Progress {
                    operation_id: job_id.clone(),
                    phase: if test_phase_bytes == 0 {
                        "completed".to_owned()
                    } else {
                        "x".repeat(test_phase_bytes)
                    },
                    completed_units: 1,
                    total_units: 1,
                })),
            })),
        };
        limits
            .check_message_bytes(frame.encoded_len())
            .map_err(StreamPreparationError::Limit)?;
        budget
            .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
            .map_err(StreamPreparationError::Limit)?;
        frames.push(frame);
    }
    Ok(frames)
}

pub(crate) fn check_event_scan_state(
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    if disconnected.is_cancelled() {
        return Err(StreamPreparationError::Cancelled);
    }
    if tokio::time::Instant::now() >= deadline {
        return Err(StreamPreparationError::Deadline);
    }
    Ok(())
}

pub(crate) fn delay_event_scan(
    delay: Duration,
    disconnected: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<(), StreamPreparationError> {
    let delay_deadline = std::time::Instant::now()
        .checked_add(delay)
        .unwrap_or_else(std::time::Instant::now);
    loop {
        check_event_scan_state(disconnected, deadline)?;
        let remaining = delay_deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

pub(crate) async fn send_frame_until(
    writer: &ConnectionWriter,
    frame: &v1::ServerFrame,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: Option<&CancellationToken>,
    test_write_delay: Duration,
) -> bool {
    enum SendOutcome {
        Written,
        Stopped,
        TransportFailed,
    }

    let cancelled = async {
        if let Some(cancellation) = cancellation {
            cancellation.cancelled().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    let write = async {
        let mut transport = writer.transport.lock().await;
        if !test_write_delay.is_zero() {
            tokio::time::sleep(test_write_delay).await;
        }
        write_frame(&mut *transport, frame, limits.max_message_bytes()).await
    };
    let outcome = tokio::select! {
        biased;
        () = writer.disconnected.cancelled() => SendOutcome::Stopped,
        () = cancelled => SendOutcome::Stopped,
        () = tokio::time::sleep_until(deadline) => SendOutcome::Stopped,
        result = write => if result.is_ok() {
            SendOutcome::Written
        } else {
            SendOutcome::TransportFailed
        },
    };
    if matches!(outcome, SendOutcome::TransportFailed) {
        writer.disconnected.cancel();
    }
    matches!(outcome, SendOutcome::Written)
}

pub(crate) async fn send_payload(
    writer: &ConnectionWriter,
    correlation_id: u64,
    payload: v1::server_frame::Payload,
    limits: ProtocolLimits,
) {
    let deadline = deadline_after(limits.deadline(fm_semantic_protocol::DeadlineKind::Request));
    send_payload_until(writer, correlation_id, payload, limits, deadline, None).await;
}

pub(crate) async fn send_payload_until(
    writer: &ConnectionWriter,
    correlation_id: u64,
    payload: v1::server_frame::Payload,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: Option<&CancellationToken>,
) {
    let response = v1::ServerFrame {
        correlation_id,
        payload: Some(payload),
    };
    if !send_frame_until(
        writer,
        &response,
        limits,
        deadline,
        cancellation,
        Duration::ZERO,
    )
    .await
    {
        return;
    }
    let end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    let _ = send_frame_until(writer, &end, limits, deadline, cancellation, Duration::ZERO).await;
}

pub(crate) async fn send_error(
    writer: &ConnectionWriter,
    correlation_id: u64,
    error: v1::ProtocolError,
    limits: ProtocolLimits,
) {
    send_payload(
        writer,
        correlation_id,
        v1::server_frame::Payload::Error(error),
        limits,
    )
    .await;
}
