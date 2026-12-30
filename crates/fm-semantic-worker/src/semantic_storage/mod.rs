//! Authoritative SQLite lifecycle catalog for worker-owned semantic indexes.
//!
//! Zvec is a derived retrieval index. Visibility, generations, occurrence
//! ownership, jobs, component revisions, and vector references are decided
//! here and survive worker restarts.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::embedding::{EmbeddingCacheKey, VectorNormalization};

mod types;

mod catalog;

mod summaries;

mod catalog_ops;

mod annotations;
pub(crate) mod labelling_memo;

pub(crate) mod analyst_decisions;
pub(crate) mod review_sample;

mod generations;

mod reader;

mod helpers;

#[cfg(test)]
mod semantic_storage_tests;

pub use analyst_decisions::chunk_hash;
pub use catalog::SemanticCatalog;
pub use helpers::StorageError;
pub(crate) use helpers::decode_vector;
pub(crate) use helpers::encode_vector;
pub(crate) use helpers::i64_generation;
pub(crate) use helpers::initialize_schema;
pub(crate) use helpers::insert_occurrence;
pub(crate) use helpers::insert_record;
pub(crate) use helpers::load_manifest;
pub(crate) use helpers::validate_identifier;
pub(crate) use helpers::validate_staged_generation;
pub use reader::CatalogReader;
pub use reader::DeletedOccurrence;
pub use reader::ReclaimStats;
pub use reader::StoredJob;
pub use review_sample::{
    ConceptPrecisionEstimate, ConceptReviewSample, MAX_REVIEW_SAMPLE, draw_stratified,
    precision_estimate, stratified_allocation, wilson_interval,
};
pub use types::AnalystDecision;
pub use types::AnalystDecisionAck;
pub use types::AnalystDecisionKind;
pub(crate) use types::CATALOG_SCHEMA_VERSION;
pub use types::ConceptAnnotation;
pub use types::ConceptAnnotationGeneration;
pub use types::ConceptEvidenceKind;
pub use types::ConceptFolderDocument;
pub use types::DerivedIndexRecord;
pub use types::DistanceMetric;
pub use types::LibraryIndexManifest;
pub(crate) use types::MAX_VISIBILITY_CANDIDATES;
pub use types::Occurrence;
pub use types::QueryEvidence;
pub use types::QueryFilters;
pub use types::StagedGeneration;
pub use types::StagedRecord;
pub use types::StoredDocumentSummary;
pub use types::StoredFacet;
pub use types::StoredSourceChunk;
pub use types::SummaryAttribution;
pub use types::SummaryAttributionSource;
pub use types::SummaryPublication;
pub use types::SummarySourceSet;
pub use types::VectorIndexKind;
pub use types::VerifiedAnalystText;
pub use types::choose_index_kind;
