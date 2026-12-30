//! Corpus-theme request dispatch, including the typed streaming path.

use super::*;
use crate::corpus_theme_proto;

fn theme_event(payload: v1::theme_event::Payload) -> v1::server_frame::Payload {
    v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
        payload: Some(payload),
    })
}

fn theme_frame(correlation_id: u64, payload: v1::theme_event::Payload) -> v1::ServerFrame {
    v1::ServerFrame {
        correlation_id,
        payload: Some(theme_event(payload)),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeFrameSendFailure {
    LimitExceeded,
    Stopped,
}

async fn send_theme_frame(
    writer: &ConnectionWriter,
    correlation_id: u64,
    payload: v1::theme_event::Payload,
    limits: ProtocolLimits,
    deadline: tokio::time::Instant,
    cancellation: &CancellationToken,
    budget: &mut StreamBudget,
) -> Result<(), ThemeFrameSendFailure> {
    let frame = theme_frame(correlation_id, payload);
    if budget
        .consume(u64::try_from(frame.encoded_len()).unwrap_or(u64::MAX))
        .is_err()
    {
        // Cancel before reporting the error: the backend may be blocked in a
        // bounded progress send, and the receiver must be closed before we
        // await another write.
        cancellation.cancel();
        return Err(ThemeFrameSendFailure::LimitExceeded);
    }
    if send_frame_until(
        writer,
        &frame,
        limits,
        deadline,
        Some(cancellation),
        Duration::ZERO,
    )
    .await
    {
        Ok(())
    } else {
        cancellation.cancel();
        Err(ThemeFrameSendFailure::Stopped)
    }
}

fn stop_theme_backend<T>(
    executed: &tokio::task::JoinHandle<T>,
    progress_receiver: &mut mpsc::Receiver<v1::ThemeProgress>,
    cancellation: &CancellationToken,
) {
    cancellation.cancel();
    // Closing the receiver wakes a backend blocked in blocking_send even if
    // the handler awaits an error frame before returning. Abort requests
    // cancellation if the task has not started; the caller drops the handle
    // on return, safely detaching a blocking task that is already running.
    progress_receiver.close();
    executed.abort();
}

async fn send_corpus_theme_error(
    writer: &ConnectionWriter,
    correlation_id: u64,
    code: v1::ErrorCode,
    message: impl Into<String>,
    limits: ProtocolLimits,
) {
    send_error(
        writer,
        correlation_id,
        protocol_error(code, message),
        limits,
    )
    .await;
}

async fn report_theme_frame_failure(
    writer: &ConnectionWriter,
    correlation_id: u64,
    failure: ThemeFrameSendFailure,
    limits: ProtocolLimits,
) {
    if failure == ThemeFrameSendFailure::LimitExceeded {
        send_corpus_theme_error(
            writer,
            correlation_id,
            v1::ErrorCode::LimitExceeded,
            "corpus theme response stream exceeded its negotiated limit",
            limits,
        )
        .await;
    }
}

fn typed_response_kind(request: &corpus_theme_ipc::ThemeRequest) -> Option<v1::ThemeResponseKind> {
    match request {
        corpus_theme_ipc::ThemeRequest::Analyze { .. } => Some(v1::ThemeResponseKind::Analyze),
        corpus_theme_ipc::ThemeRequest::Concepts { .. } => {
            Some(v1::ThemeResponseKind::ConceptThemes)
        }
        corpus_theme_ipc::ThemeRequest::LabelConcepts { .. } => {
            Some(v1::ThemeResponseKind::LabelConcepts)
        }
        corpus_theme_ipc::ThemeRequest::Status { .. }
        | corpus_theme_ipc::ThemeRequest::Sources { .. }
        | corpus_theme_ipc::ThemeRequest::RecordAnalystDecision { .. }
        | corpus_theme_ipc::ThemeRequest::AnalystExamples { .. }
        | corpus_theme_ipc::ThemeRequest::ConceptReviewSample { .. }
        | corpus_theme_ipc::ThemeRequest::Gaps { .. }
        | corpus_theme_ipc::ThemeRequest::ConceptVectorsStored { .. }
        | corpus_theme_ipc::ThemeRequest::StoreConceptVectors { .. }
        | corpus_theme_ipc::ThemeRequest::ChunkEvidence { .. }
        | corpus_theme_ipc::ThemeRequest::ConceptAnalysis { .. }
        | corpus_theme_ipc::ThemeRequest::ConceptRecords { .. } => None,
    }
}

/// Handles both wire formats. Legacy JSON keeps its original bounded encoder;
/// typed requests use header/progress/page/end events and never call that
/// thinning encoder.
pub(crate) async fn handle_corpus_themes(
    request: v1::CorpusThemesRequest,
    correlation_id: u64,
    state: Arc<RuntimeState>,
    connection: Arc<ConnectionState>,
    writer: Arc<ConnectionWriter>,
    request_registration: RequestRegistration,
    typed_rpc: bool,
) {
    let registration_guard = matches!(&request_registration, RequestRegistration::Registered(_))
        .then(|| RequestRegistrationGuard {
            connection: Arc::clone(&connection),
            request_id: request.request_id.clone(),
        });
    if !session_matches(&connection, request.session.as_ref()) {
        send_corpus_theme_error(
            &writer,
            correlation_id,
            v1::ErrorCode::Unauthenticated,
            "session rejected",
            state.config.limits,
        )
        .await;
        return;
    }
    let Some(backend) = state.corpus_theme_backend.clone() else {
        send_corpus_theme_error(
            &writer,
            correlation_id,
            v1::ErrorCode::Unavailable,
            "corpus themes are unavailable",
            state.config.limits,
        )
        .await;
        return;
    };
    let typed_request = match corpus_theme_proto::request_from_wire(&request) {
        Ok(request) => request,
        Err(_) => {
            send_corpus_theme_error(
                &writer,
                correlation_id,
                v1::ErrorCode::InvalidRequest,
                "corpus theme request is malformed",
                state.config.limits,
            )
            .await;
            return;
        }
    };
    // The two RPCs have distinct wire contracts. In particular, a typed RPC
    // must not silently downgrade to legacy JSON, and a legacy RPC must not
    // accept a typed operation without its typed frame.
    if typed_rpc != typed_request.is_some() {
        send_corpus_theme_error(
            &writer,
            correlation_id,
            v1::ErrorCode::InvalidRequest,
            "corpus theme request does not match its RPC",
            state.config.limits,
        )
        .await;
        return;
    }
    let typed = typed_rpc;
    let theme_request = match typed_request {
        Some(request) => request,
        None => match corpus_theme_ipc::decode_request(&request.payload) {
            Ok(request) => request,
            Err(_) => {
                send_corpus_theme_error(
                    &writer,
                    correlation_id,
                    v1::ErrorCode::InvalidRequest,
                    "corpus theme request is malformed",
                    state.config.limits,
                )
                .await;
                return;
            }
        },
    };
    let (cancellation, _registration_guard) = match request_registration {
        RequestRegistration::Registered(cancellation) => (cancellation, registration_guard),
        RequestRegistration::Duplicate | RequestRegistration::Unregistered => {
            send_corpus_theme_error(
                &writer,
                correlation_id,
                v1::ErrorCode::InvalidRequest,
                "request identifier is missing or already active",
                state.config.limits,
            )
            .await;
            return;
        }
    };
    if cancellation.is_cancelled() {
        send_corpus_theme_error(
            &writer,
            correlation_id,
            v1::ErrorCode::Cancelled,
            "corpus theme operation cancelled",
            state.config.limits,
        )
        .await;
        return;
    }

    let mut budget = StreamBudget::new(state.config.limits.max_stream_bytes());
    let deadline = deadline_after(
        state
            .config
            .limits
            .deadline(fm_semantic_protocol::DeadlineKind::Stream),
    );
    let response_kind = if typed {
        let Some(kind) = typed_response_kind(&theme_request) else {
            send_corpus_theme_error(
                &writer,
                correlation_id,
                v1::ErrorCode::InvalidRequest,
                "typed corpus theme operation is not streamable",
                state.config.limits,
            )
            .await;
            return;
        };
        // The header precedes backend execution. Its kind is known from the
        // request; the final page count is carried by the end frame.
        if let Err(failure) = send_theme_frame(
            &writer,
            correlation_id,
            v1::theme_event::Payload::Header(v1::ThemeResponseHeader { kind: kind.into() }),
            state.config.limits,
            deadline,
            &cancellation,
            &mut budget,
        )
        .await
        {
            report_theme_frame_failure(&writer, correlation_id, failure, state.config.limits).await;
            return;
        }
        Some(kind)
    } else {
        None
    };

    let disconnected = connection.disconnected.clone();
    let task_cancellation = cancellation.clone();
    // The backend callback is synchronous, so a bounded queue applies
    // backpressure with blocking_send instead of letting progress accumulate
    // without bound. The writer still charges every frame to StreamBudget in
    // order; no progress is coalesced or silently discarded.
    const PROGRESS_QUEUE_CAPACITY: usize = 16;
    let (progress_sender, mut progress_receiver) = mpsc::channel(PROGRESS_QUEUE_CAPACITY);
    let callback_sender = progress_sender.clone();
    let callback_cancellation = task_cancellation.clone();
    let executed = tokio::task::spawn_blocking(move || {
        if typed {
            backend.handle_with_progress(theme_request, &task_cancellation, &move |done, total| {
                if callback_sender
                    .blocking_send(v1::ThemeProgress { done, total })
                    .is_err()
                {
                    // The writer failed and closed the receiver. Cancel the
                    // same token so a cooperative backend stops promptly.
                    callback_cancellation.cancel();
                }
            })
        } else {
            backend.handle(theme_request, &task_cancellation)
        }
    });
    drop(progress_sender);

    let mut progress_state = corpus_theme_proto::ThemeProgressState::default();
    let mut executed = executed;
    let result = if typed {
        let mut progress_open = true;
        let result = loop {
            if !progress_open {
                break (&mut executed).await;
            }
            tokio::select! {
                join = &mut executed => break join,
                maybe = progress_receiver.recv() => {
                    match maybe {
                        Some(progress) => {
                            if progress_state.push(&progress).is_err() {
                                stop_theme_backend(
                                    &executed,
                                    &mut progress_receiver,
                                    &cancellation,
                                );
                                send_corpus_theme_error(
                                    &writer,
                                    correlation_id,
                                    v1::ErrorCode::InvalidRequest,
                                    "worker emitted invalid corpus theme progress",
                                    state.config.limits,
                                )
                                .await;
                                return;
                            }
                            if let Err(failure) = send_theme_frame(
                                &writer,
                                correlation_id,
                                v1::theme_event::Payload::Progress(progress),
                                state.config.limits,
                                deadline,
                                &cancellation,
                                &mut budget,
                            )
                            .await
                            {
                                stop_theme_backend(
                                    &executed,
                                    &mut progress_receiver,
                                    &cancellation,
                                );
                                report_theme_frame_failure(
                                    &writer,
                                    correlation_id,
                                    failure,
                                    state.config.limits,
                                )
                                .await;
                                return;
                            }
                        }
                        None => progress_open = false,
                    }
                }
                () = disconnected.cancelled() => {
                    stop_theme_backend(&executed, &mut progress_receiver, &cancellation);
                    return;
                }
            }
        };
        // The backend callback completes before its join result. Drain anything
        // still queued so no progress item is lost when the join wins the select.
        while let Ok(progress) = progress_receiver.try_recv() {
            if progress_state.push(&progress).is_err() {
                stop_theme_backend(&executed, &mut progress_receiver, &cancellation);
                send_corpus_theme_error(
                    &writer,
                    correlation_id,
                    v1::ErrorCode::InvalidRequest,
                    "worker emitted invalid corpus theme progress",
                    state.config.limits,
                )
                .await;
                return;
            }
            if let Err(failure) = send_theme_frame(
                &writer,
                correlation_id,
                v1::theme_event::Payload::Progress(progress),
                state.config.limits,
                deadline,
                &cancellation,
                &mut budget,
            )
            .await
            {
                stop_theme_backend(&executed, &mut progress_receiver, &cancellation);
                report_theme_frame_failure(&writer, correlation_id, failure, state.config.limits)
                    .await;
                return;
            }
        }
        result
    } else {
        let result = tokio::select! {
            result = executed => result,
            () = disconnected.cancelled() => {
                cancellation.cancel();
                return;
            }
        };
        result
    };
    let response = match result {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => match corpus_theme_ipc::failure_of(error) {
            Ok(failure) => corpus_theme_ipc::ThemeResponse::Failure(failure),
            Err(_) => {
                send_corpus_theme_error(
                    &writer,
                    correlation_id,
                    v1::ErrorCode::Cancelled,
                    "corpus theme operation cancelled",
                    state.config.limits,
                )
                .await;
                return;
            }
        },
        Err(_) => {
            send_corpus_theme_error(
                &writer,
                correlation_id,
                v1::ErrorCode::Internal,
                "corpus theme operation failed",
                state.config.limits,
            )
            .await;
            return;
        }
    };

    if typed
        && !matches!(&response, corpus_theme_ipc::ThemeResponse::Failure(_))
        && progress_state.finish().is_err()
    {
        cancellation.cancel();
        send_corpus_theme_error(
            &writer,
            correlation_id,
            v1::ErrorCode::InvalidRequest,
            "worker emitted incomplete corpus theme progress",
            state.config.limits,
        )
        .await;
        return;
    }

    if !typed {
        match corpus_theme_ipc::encode_response_bounded(
            response,
            knowledge_response_budget(state.config.limits),
        ) {
            Ok(payload) => {
                send_payload(
                    &writer,
                    correlation_id,
                    v1::server_frame::Payload::CorpusThemes(v1::CorpusThemesResponse { payload }),
                    state.config.limits,
                )
                .await;
            }
            Err(error) => {
                send_corpus_theme_error(
                    &writer,
                    correlation_id,
                    v1::ErrorCode::LimitExceeded,
                    error.to_string(),
                    state.config.limits,
                )
                .await;
            }
        }
        return;
    }

    let stream = match corpus_theme_proto::response_to_pages(
        response,
        knowledge_response_budget(state.config.limits),
    ) {
        Ok(stream) => stream,
        Err(error) => {
            send_corpus_theme_error(
                &writer,
                correlation_id,
                v1::ErrorCode::LimitExceeded,
                error.to_string(),
                state.config.limits,
            )
            .await;
            return;
        }
    };
    if response_kind != Some(stream.kind) && stream.kind != v1::ThemeResponseKind::Failure {
        send_corpus_theme_error(
            &writer,
            correlation_id,
            v1::ErrorCode::Internal,
            "typed corpus theme response kind changed",
            state.config.limits,
        )
        .await;
        return;
    }
    let stream_end = v1::ServerFrame {
        correlation_id,
        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
    };
    // Reserve enough room for a truthful terminal frame even when every flag
    // and the widest page count are needed.
    let reserve = theme_frame(
        correlation_id,
        v1::theme_event::Payload::End(v1::ThemeResponseEnd {
            truncated: true,
            page_count: u64::MAX,
            non_sampleable_truncated: true,
            map_points_truncated: true,
        }),
    )
    .encoded_len()
        + stream_end.encoded_len();
    let reserve = u64::try_from(reserve).unwrap_or(u64::MAX);
    let bounded = corpus_theme_proto::bound_pages(
        stream.pages,
        budget.consumed(),
        state.config.limits.max_stream_bytes(),
        reserve,
        |frame| {
            let payload = v1::theme_event::Payload::Page(frame.page.clone());
            u64::try_from(theme_frame(correlation_id, payload).encoded_len()).unwrap_or(u64::MAX)
        },
    );
    let corpus_theme_proto::BoundedThemePages {
        page_count,
        pages,
        truncated,
        non_sampleable_truncated,
        map_points_truncated,
    } = bounded;
    for frame in pages {
        let payload = v1::theme_event::Payload::Page(frame.page);
        if let Err(failure) = send_theme_frame(
            &writer,
            correlation_id,
            payload,
            state.config.limits,
            deadline,
            &cancellation,
            &mut budget,
        )
        .await
        {
            report_theme_frame_failure(&writer, correlation_id, failure, state.config.limits).await;
            return;
        }
    }
    if let Err(failure) = send_theme_frame(
        &writer,
        correlation_id,
        v1::theme_event::Payload::End(v1::ThemeResponseEnd {
            truncated,
            page_count,
            non_sampleable_truncated,
            map_points_truncated,
        }),
        state.config.limits,
        deadline,
        &cancellation,
        &mut budget,
    )
    .await
    {
        report_theme_frame_failure(&writer, correlation_id, failure, state.config.limits).await;
        return;
    }
    if !send_frame_until(
        &writer,
        &stream_end,
        state.config.limits,
        deadline,
        Some(&cancellation),
        Duration::ZERO,
    )
    .await
    {
        cancellation.cancel();
    }
}

#[cfg(test)]
#[path = "theme_dispatch_tests.rs"]
mod tests;
