//! The optional semantic subsystem and the knowledge models above it (task 0378).
//!
//! Library consent and cleanup, indexing, OCR remediation, managed components, the structured
//! knowledge model and its rule-based query language live here, behind the worker boundary.
//! `fm-application` composes them and maps results to host DTOs; nothing in this crate depends
//! on `fm-application`.

pub mod cases;
pub mod corpus_theme_export;
pub mod corpus_themes;
pub mod document_conversion;
pub mod document_summary;
pub mod error;
pub mod knowledge_answer;
pub mod knowledge_mapping;
pub mod knowledge_search;
pub mod knowledge_service;
pub mod llm_gateway;
pub mod rag;
#[cfg(test)]
mod test_llm;

pub use error::KnowledgeError;
pub use rejection::Rejection;
pub mod knowledge;
pub mod knowledge_dsl;
#[cfg(feature = "evaluation")]
pub mod knowledge_evaluation;
pub mod knowledge_evidence_cache;
pub mod knowledge_release;
pub mod labelling;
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
pub mod semantic_worker_lock;
pub mod stance;
