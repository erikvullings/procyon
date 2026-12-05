//! Application services (specification §7).
//!
//! `FileManagerService` exposes methods corresponding to user intentions -
//! navigate, start an operation, invoke an action - rather than raw filesystem
//! primitives. Both the Axum host and the Tauri host are thin adapters over
//! this crate, which is what guarantees the two behave identically.

mod action;
mod action_invoker;
mod agent_host;
pub mod app_data;
mod archive_summary;
mod attribute_change;
mod chat;
mod chat_agent;
mod chat_conversations;
mod checksum_coordinator;
mod connection_facade;
mod content_streaming;
pub mod corpus_theme_export;
pub mod corpus_themes;
pub mod diagnostics;
mod directory;
mod disk_usage;
mod disk_usage_cleanup;
mod disk_usage_coordinator;
mod document_conversion;
pub mod document_summary;
mod docx_preview;
mod error;
mod file_assistant;
mod file_diff;
mod file_editor;
mod file_tags;
mod file_templates;
mod folder_size;
mod folder_views;
mod ftp;
mod geo_files;
mod geo_transform;
mod git_repository;
mod git_sync;
pub mod image_generation;
pub mod image_generation_transport;
mod image_metadata;
mod image_metadata_edit;
mod image_prompts;
mod image_summary;
pub mod knowledge;
mod knowledge_answer;
pub mod knowledge_dsl;
#[cfg(feature = "evaluation")]
pub mod knowledge_evaluation;
mod knowledge_evidence_cache;
mod knowledge_mapping;
pub mod knowledge_release;
pub mod knowledge_search;
mod knowledge_service;
mod link_doctor;
mod link_extract;
mod link_operation;
pub mod llm_profiles;
mod map_tiles;
mod mcp;
pub mod media_stream;
pub mod model_thinking;
pub mod rejection;
mod split_combine;
mod split_manifest;
mod toolbar_layout;
mod viewer_warning;
/// MIME type of generated thumbnail bytes (PNG for icons, JPEG otherwise).
pub use fm_metadata::thumbnail_content_type;
pub use map_tiles::MapTile;
#[cfg(test)]
mod appendable_test_provider;
mod folder_filing;
mod metadata_tokens;
mod music_duplicates;
mod notes;
mod onedrive;
mod operation_history;
mod operation_planner;
mod operations_coordinator;
mod os_file_clipboard;
mod path_expansion;
mod platform_mapping;
mod plugin_manager;
mod pptx_preview;
pub mod rag;
mod rag_query_planning;
mod remote_terminal;
mod s3;
mod search_comparison_coordinator;
pub mod semantic;
pub mod semantic_component_mapping;
pub mod semantic_components;
#[cfg(feature = "evaluation")]
pub mod semantic_evaluation;
pub mod semantic_hardening;
pub mod semantic_indexing;
pub mod semantic_ingestion;
pub mod semantic_library;
pub mod semantic_library_mapping;
pub mod semantic_model_change;
pub mod semantic_ocr;
pub mod semantic_ocr_mapping;
#[cfg(feature = "evaluation")]
pub mod semantic_production_evaluation;
mod semantic_residency;
pub mod semantic_vocabulary;
mod service;
mod service_config;
mod settings_mapping;
mod snapshot_format;
mod snapshots;
mod sqlite_view;
mod ssh;
mod structured_view;
mod sync_profile_mapping;
mod terminal_assist;
mod thumbnails;
mod transfer_conflicts;
mod transfer_recovery;
mod tree_walk;
mod watched_folders;
mod webdav;
pub mod workspace;

pub use action::{ActionRegistry, DuplicateActionId};
pub use directory::DirectoryService;
pub use error::ApplicationError;
pub use fm_ssh::{RemoteShellChannel, RemoteShellEvent, RemoteShellReader, RemoteShellWriter};
pub use plugin_manager::PluginPanel;
pub use rejection::Rejection;
pub use service::FileManagerService;
pub use service_config::ServiceConfig;
pub use watched_folders::{CleanupMove, CleanupPreview};
