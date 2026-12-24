//! Resumable worker-side semantic ingestion pipeline.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fm_semantic_conversion::{
    Cancellation, CancellationSignal, Chunker, ConversionBudgets, ConversionContext,
    ConversionOutcome, DocumentConverter, DocumentMetadata, FormatKind, SourceContent,
};
use fm_semantic_docling::converter_with_baseline_fallback;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::embedding::{
    EMBEDDING_PREPROCESSING_VERSION, EmbeddingCacheKey, EmbeddingError, EmbeddingModelIdentity,
    LocalEmbeddingRuntime, case_fold_embedding_input,
};
use crate::semantic_storage::{
    LibraryIndexManifest, Occurrence, SemanticCatalog, StagedGeneration, StagedRecord, StorageError,
};
use crate::{IngestionState, WorkerIngestionBackend, WorkerIngestionInput, WorkerIngestionJob};

mod planning;

mod backend;

mod coordinator;

mod helpers;

#[cfg(test)]
mod ingestion_tests_1;

#[cfg(test)]
mod ingestion_tests_2;

#[cfg(test)]
pub(crate) use backend::{parse_jsonl_mapping, parse_jsonl_window};
pub use helpers::IngestionError;
pub use helpers::IngestionReceipt;
pub(crate) use helpers::TokenSignal;
pub(crate) use helpers::is_media_type;
pub(crate) use helpers::jsonl_coverage_notes;
pub(crate) use helpers::jsonl_facet_coverage_notes;
pub(crate) use helpers::jsonl_invalid_facet_counts;
pub(crate) use helpers::record_id;
pub(crate) use helpers::sha256_hex;
pub(crate) use helpers::structural_role;
pub use planning::DerivedIndex;
pub use planning::DerivedRecord;
pub use planning::DocumentEmbeddingInput;
#[cfg(test)]
pub(crate) use planning::EMBEDDING_CHECKPOINT_INPUTS;
pub use planning::EmbeddingProvider;
pub use planning::IngestionCoordinator;
pub use planning::IngestionDocument;
pub use planning::IngestionEventSink;
pub use planning::IngestionProgress;
pub use planning::IngestionStage;
pub use planning::InteractivePriority;
pub use planning::InteractiveQueryGuard;
pub use planning::JsonlWindowSet;
pub use planning::MediaEmbedding;
#[cfg(feature = "experimental-large-pdf")]
pub use planning::PdfTextSource;
pub use planning::PipelineIngestionBackend;
pub use planning::ResourceProbe;
pub use planning::ResourceState;
pub use planning::WINDOW_OCCURRENCE_SEPARATOR;
pub(crate) use planning::is_corrupted_pdf_text;
pub(crate) use planning::is_pdf_navigation;
pub use planning::retry_backoff;
