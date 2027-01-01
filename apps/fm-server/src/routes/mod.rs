//! Route handlers, kept thin: they only map request -> service call -> DTO
//! (spec §3 rule 2).

pub(crate) mod action;
pub(crate) mod application_uninstall;
pub(crate) mod attributes;
pub(crate) mod auth;
pub(crate) mod automation_rule;
pub(crate) mod calculator;
pub(crate) mod cases;
pub(crate) mod chat;
pub(crate) mod checksum;
pub(crate) mod comparison;
pub(crate) mod concept_records;
pub(crate) mod connection;
pub(crate) mod corpus_themes;
pub(crate) mod diagnostics;
pub(crate) mod directory;
pub(crate) mod document_preview;
pub(crate) mod document_summary;
pub(crate) mod download_zip;
pub(crate) mod encrypted_folders;
pub(crate) mod events;
pub(crate) mod extended_attributes;
pub(crate) mod faces;
pub(crate) mod file_assistant;
pub(crate) mod files;
pub(crate) mod folder_views;
pub(crate) mod git;
pub(crate) mod health;
pub(crate) mod hydration;
pub(crate) mod icons;
pub(crate) mod image_generation;
pub(crate) mod image_prompts;
pub(crate) mod knowledge;
pub(crate) mod labelling;
pub(crate) mod link_doctor;
pub(crate) mod llm_profile;
pub(crate) mod map;
pub(crate) mod mcp;
pub(crate) mod media;
pub(crate) mod music_duplicates;
pub(crate) mod name_index;
pub(crate) mod network;
pub(crate) mod new_files;
pub(crate) mod notes;
pub(crate) mod onedrive_authorization;
pub(crate) mod operation;
pub(crate) mod photos;
pub(crate) mod plugin;
pub(crate) mod rag;
pub(crate) mod recipe;
pub(crate) mod renditions;
pub(crate) mod runtime;
pub(crate) mod search;
pub(crate) mod semantic_components;
pub(crate) mod semantic_library;
pub(crate) mod semantic_vocabulary;
pub(crate) mod settings;
pub(crate) mod settings_bundle;
pub(crate) mod shares;
pub(crate) mod snapshots;
pub(crate) mod split;
pub(crate) mod stance;
pub(crate) mod system_location;
pub(crate) mod terminal;
pub(crate) mod theme_gaps;
pub(crate) mod thumbnails;
pub(crate) mod toolbar_layout;
pub(crate) mod trash;
pub(crate) mod uploads;
pub(crate) mod vault;
pub(crate) mod video;
pub(crate) mod volume;
pub(crate) mod workspace;

use utoipa::OpenApi;

/// OpenAPI document metadata. Operation schemas are collected automatically
/// from the `#[utoipa::path]` annotations on the handlers above as they are
/// registered with `utoipa_axum::routes!`. Schemas that only reach clients through events (such
/// as disk-usage results) are listed explicitly so generated client models stay in sync.
#[derive(OpenApi)]
#[openapi(
    info(title = "File Manager API", version = "1.0.0"),
    components(schemas(
        fm_transport_dto::ScanDiskUsageResponseDto,
        fm_transport_dto::DiskUsageTreeDto
    ))
)]
struct ApiDoc;

/// Builds the base OpenAPI document that routes are registered into.
pub(crate) fn api_doc() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

pub(crate) mod watched_folders;
