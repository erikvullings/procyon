//! Application services (specification §7).
//!
//! `FileManagerService` exposes methods corresponding to user intentions -
//! navigate, start an operation, invoke an action - rather than raw filesystem
//! primitives. Both the Axum host and the Tauri host are thin adapters over
//! this crate, which is what guarantees the two behave identically.

mod agent;
mod files;
mod media;
mod operations;
mod remote;
mod settings;
// The modules keep their `crate::name` paths after being grouped into folders.
use agent::{
    action, action_invoker, agent_host, chat, chat_agent, chat_conversations, mcp, notes,
    plugin_manager, terminal_assist,
};
pub use agent::{llm_profiles, model_thinking};
use files::{
    archive_summary, attribute_change, checksum_coordinator, content_streaming, directory,
    disk_usage, disk_usage_cleanup, disk_usage_coordinator, file_assistant, file_diff, file_editor,
    file_tags, file_templates, folder_filing, folder_size, folder_views, geo_files, geo_transform,
    git_repository, git_sync, link_doctor, link_extract, link_operation, music_duplicates,
    os_file_clipboard, path_expansion, snapshot_format, snapshots, split_combine, split_manifest,
    sqlite_view, structured_view, tree_walk, viewer_warning, watched_folders,
};
use media::{
    docx_preview, image_metadata, image_metadata_edit, image_prompts, image_summary, map_tiles,
    metadata_tokens, pptx_preview, thumbnails,
};
pub use media::{image_generation, image_generation_transport, media_stream};
use operations::{
    operation_history, operation_planner, operations_coordinator, search_comparison_coordinator,
    transfer_conflicts, transfer_recovery,
};
use remote::{connection_facade, ftp, onedrive, remote_terminal, s3, ssh, webdav};
pub use settings::{app_data, semantic_component_mapping, semantic_library_mapping};
use settings::{
    platform_mapping, service_config, settings_mapping, sync_profile_mapping, toolbar_layout,
};

pub use fm_knowledge::{
    KnowledgeError, Rejection, corpus_theme_export, corpus_themes, document_conversion,
    document_summary, knowledge, knowledge_answer, knowledge_dsl, knowledge_evidence_cache,
    knowledge_mapping, knowledge_release, knowledge_search, knowledge_service, rag,
    rag_query_planning, rejection, semantic, semantic_components, semantic_hardening,
    semantic_indexing, semantic_ingestion, semantic_library, semantic_model_change, semantic_ocr,
    semantic_ocr_mapping, semantic_residency, semantic_vocabulary,
};
#[cfg(feature = "evaluation")]
pub use fm_knowledge::{knowledge_evaluation, semantic_evaluation, semantic_production_evaluation};
pub mod diagnostics;
mod error;
#[cfg(test)]
mod knowledge_service_tests;
/// MIME type of generated thumbnail bytes (PNG for icons, JPEG otherwise).
pub use fm_metadata::thumbnail_content_type;
pub use map_tiles::MapTile;
#[cfg(test)]
mod appendable_test_provider;
mod service;
pub mod workspace;

pub use action::{ActionRegistry, DuplicateActionId};
pub use directory::DirectoryService;
pub use error::{ApplicationError, RejectionExt};
pub use fm_ssh::{RemoteShellChannel, RemoteShellEvent, RemoteShellReader, RemoteShellWriter};
pub use plugin_manager::PluginPanel;
pub use service::FileManagerService;
pub use service_config::ServiceConfig;
pub use watched_folders::{CleanupMove, CleanupPreview};
