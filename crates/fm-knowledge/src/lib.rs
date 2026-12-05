//! The optional semantic subsystem and the knowledge models above it (task 0378).
//!
//! Library consent and cleanup, indexing, OCR remediation, managed components, the structured
//! knowledge model and its rule-based query language live here, behind the worker boundary.
//! `fm-application` composes them and maps results to host DTOs; nothing in this crate depends
//! on `fm-application`.

pub mod corpus_theme_export;
pub mod document_conversion;
pub mod error;

pub use error::KnowledgeError;
pub use rejection::Rejection;
pub mod knowledge;
pub mod knowledge_dsl;
pub mod knowledge_evidence_cache;
pub mod knowledge_release;
pub mod rag_query_planning;
pub mod rejection;
pub mod semantic;
pub mod semantic_components;
#[cfg(feature = "evaluation")]
pub mod semantic_evaluation;
pub mod semantic_hardening;
pub mod semantic_indexing;
pub mod semantic_ingestion;
pub mod semantic_library;
pub mod semantic_model_change;
pub mod semantic_ocr;
pub mod semantic_ocr_mapping;
#[cfg(feature = "evaluation")]
pub mod semantic_production_evaluation;
pub mod semantic_residency;
pub mod semantic_vocabulary;
