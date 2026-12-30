//! Local IPC client, launcher, and isolated semantic worker runtime.
//!
//! Only opaque identifiers, metadata, and caller-provided bytes cross this
//! boundary. The worker has no file-provider or network-facing dependency.

pub mod advanced;
pub mod concept_analysis;
pub mod concept_records;
pub mod concept_vector_sets;
mod corpus_projection;
pub mod corpus_theme_ipc;
mod corpus_theme_proto;
pub mod corpus_theme_storage;
pub mod corpus_themes;
#[cfg(feature = "semantic-runtime")]
pub mod developer_bundle;
#[cfg(feature = "semantic-runtime")]
mod developer_onnx;
pub mod document_summary;
pub mod embedding;
pub mod face_models;
#[cfg(feature = "faces-onnx")]
pub mod face_onnx;
#[cfg(feature = "faces")]
pub mod face_pipeline;
#[cfg(feature = "faces")]
pub mod face_vectors;
pub mod facet_filter;
#[cfg(feature = "gemma-probe")]
pub mod gemma_audio;
#[cfg(feature = "gemma-probe")]
pub mod gemma_audio_decode;
#[cfg(feature = "gemma-probe")]
pub mod gemma_audio_features;
#[cfg(feature = "gemma-probe")]
mod gemma_compute;
#[cfg(feature = "gemma-probe")]
pub mod gemma_embedding;
#[cfg(feature = "gemma-probe")]
pub mod gemma_fusion;
#[cfg(feature = "gemma-launch")]
pub mod gemma_launch;
#[cfg(feature = "gemma-probe")]
pub mod gemma_multimodal;
#[cfg(feature = "gemma-probe")]
pub mod gemma_native;
#[cfg(feature = "gemma-probe")]
pub mod gemma_probe;
#[cfg(feature = "gemma-probe")]
pub mod gemma_vision;
#[cfg(feature = "gemma-probe")]
pub mod gemma_visual;
pub mod ingestion;
mod kmeans;
pub mod knowledge_ipc;
pub mod knowledge_retrieval;
#[cfg(any(feature = "faces-onnx", feature = "semantic-runtime"))]
mod onnx_environment;
#[cfg(feature = "experimental-pdf-render")]
mod pdf_render_child;
#[cfg(feature = "experimental-large-pdf")]
pub mod pdf_text_child;
pub mod photo_clusters;
pub mod photo_ipc;
#[cfg(feature = "zvec")]
pub mod photo_vectors;
pub mod pinned_chunk;
pub mod rag_retrieval;
pub mod representative_selection;
pub mod semantic_search;
pub mod semantic_storage;
pub mod theme_gaps;
pub mod vocabulary_labelling;
pub mod vocabulary_themes;
#[cfg(feature = "zvec")]
pub mod zvec_storage;

mod client;
mod client_types;
mod connector;
#[cfg(test)]
mod connector_tests;
mod dispatch;
mod endpoint;
mod server;
mod server_helpers;
mod server_scans;
mod server_util;
#[cfg(test)]
mod tests;
mod theme_dispatch;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) use client::{TextEmbeddingBackend, deadline_after, spawn_best_effort_cancellation};
pub(crate) use client_types::{
    BoxedIo, ClientInner, ConnectionWriter, PendingCancellation, PendingRequest, PendingResponse,
    discover_desktop_worker, endpoint_is_absent_or_stale, spawn_child_reaper,
};
pub use client_types::{
    ConceptFolderQuery, IngestionJobStatus, IngestionMedia, IngestionScope, IngestionState,
    SearchResult, WorkerClient, WorkerHealth, WorkerIngestionBackend, WorkerIngestionInput,
    WorkerIngestionJob, WorkerKnowledgeBackend, WorkerProgressEvent, WorkerQueryBackend,
    WorkerQueryInput,
};
pub use connector::{
    DeveloperManagedWorkerResolver, DeveloperModelPackResolver, DeveloperOcrExecutableResolver,
    DeveloperOcrResolvers, ManagedModel, ManagedWorkerLaunch, ManagedWorkerResolver,
    OcrRetentionDirectoryResolver, WorkerConnector,
};
pub(crate) use dispatch::handle_frame;
pub use endpoint::{
    ClientError, Endpoint, LaunchSecret, PipeSecurityError, ServerError, WorkerConfig,
    is_local_named_pipe_endpoint, owner_only_pipe_sddl,
};
use fm_semantic_protocol::{
    DeadlineKind, FrameError, LimitError, NegotiatedLimitsError, NegotiationError, Negotiator,
    ProtocolLimits, ProtocolVersion, RequestValidationError, SessionToken, StreamBudget,
    VersionRange, read_frame, v1, validate_ingestion_with_limits, validate_knowledge_search,
    validate_query, write_frame,
};
use prost::Message;
pub use server::WorkerServer;
pub(crate) use server::{
    AuthenticatedSession, ConnectionState, Document, Job, PendingContent, PendingIngestion,
    PendingIngestionExpiration, RequestRegistration, RequestRegistrationGuard, RuntimeState,
    StreamPreparationError, knowledge_response_budget, knowledge_retrieval_error,
    run_photo_vectors, run_text_embeddings, serve_connection,
};
pub(crate) use server_helpers::{
    cancel_connection_work, complete_ingestion, discard_pending_ingestion,
    expire_pending_ingestion, register_cancellation, send_query_results,
};
pub(crate) use server_scans::{
    EventScan, QueryScan, bounded_event_frames, bounded_query_frames, bounded_result_frames,
    send_bounded_stream_frame, send_error, send_event_snapshot, send_frame_until, send_payload,
    send_payload_until,
};
pub use server_util::run_desktop_worker;
#[cfg(feature = "semantic-runtime")]
pub(crate) use server_util::run_desktop_worker_with_factory;
pub(crate) use server_util::{
    connect_local, ensure_runtime_directory, launch_identity, negotiation_error, now_millis,
    protocol_error, read_launch_identity, read_secret_file, request_validation_error, run_local,
    secret_matches, secure_file, session_matches, write_launch_identity, write_secret_file,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex as AsyncMutex, Notify, OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio_util::sync::CancellationToken;
