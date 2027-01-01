//! Library surface for the Axum host (task 0008).
//!
//! Split out from `main.rs` so integration tests can build the exact router
//! `main` serves and drive it with `axum::serve` on an ephemeral port.

pub mod accessible_roots;
pub mod audit;
pub mod auth;
mod body_limit;
pub mod config;
pub mod credentials;
mod error;
mod event_presence;
pub mod openapi_export;
mod platform;
mod rate_limit;
mod routes;
mod security;
mod shares;
mod state;
mod uploads;

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, HeaderValue, Method};
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_transport_dto::RuntimeKindDto;
use tokio_util::sync::CancellationToken;
use tower::ServiceBuilder;
use tower_http::ServiceBuilderExt;
use tower_http::cors::CorsLayer;
use tower_http::request_id::{MakeRequestUuid, RequestId};
use tower_http::trace::TraceLayer;
use utoipa_axum::router::OpenApiRouter;
use utoipa_swagger_ui::SwaggerUi;

use config::ServerConfig;
use state::AppState;

const VOCABULARY_BODY_LIMIT: usize = 17 * 1024 * 1024;

/// The semantic library routes, built apart so `api_router`'s stack frame stays small enough for
/// a debug-build test thread.
fn semantic_library_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(
            routes::semantic_library::get_semantic_library_capabilities
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::get_semantic_library_status
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::update_gemma_media
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::get_semantic_folder_status
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::inspect_semantic_jsonl_file
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::preview_semantic_enrolment
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::confirm_semantic_enrolment
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::plan_semantic_exclusion
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::confirm_semantic_exclusion
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::resume_semantic_cleanup
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::pause_semantic_library
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::resume_semantic_library
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::update_semantic_eligibility_overrides
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::update_semantic_root_workspaces
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_library::rescan_semantic_root
        ))
}

/// The corpus theme routes (tasks 0284, 0456), built apart so `api_router`'s stack frame stays
/// small enough for a debug-build test thread.
fn corpus_themes_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::get_corpus_theme_status
        ))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::analyze_corpus_themes
        ))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::analyze_vocabulary_themes
        ))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::get_corpus_theme_sources
        ))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::record_analyst_decision
        ))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::apply_analyst_examples
        ))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::sample_concept_hits
        ))
        .routes(utoipa_axum::routes!(routes::cases::list_cases))
        .routes(utoipa_axum::routes!(routes::cases::update_case))
        .routes(utoipa_axum::routes!(routes::cases::export_case))
        .routes(utoipa_axum::routes!(routes::cases::verify_case_manifest))
        .routes(utoipa_axum::routes!(
            routes::concept_records::concept_analysis
        ))
        .routes(utoipa_axum::routes!(
            routes::concept_records::concept_records
        ))
        .routes(utoipa_axum::routes!(routes::concept_records::best_sentence))
        .routes(utoipa_axum::routes!(routes::labelling::labelling_jobs))
        .routes(utoipa_axum::routes!(
            routes::labelling::cancel_labelling_job
        ))
        .routes(utoipa_axum::routes!(routes::stance::verify_concept_hits))
        .routes(utoipa_axum::routes!(routes::stance::stance_job_status))
        .routes(utoipa_axum::routes!(routes::stance::cancel_stance_job))
        .routes(utoipa_axum::routes!(routes::stance::overrule_stance))
        .routes(utoipa_axum::routes!(
            routes::corpus_themes::export_corpus_themes
        ))
}

/// The photo source filter routes (task 0431), built apart for the same reason.
fn photo_source_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(routes::photos::list_photos_by_source))
        .routes(utoipa_axum::routes!(
            routes::photos::select_photos_by_source
        ))
        .routes(utoipa_axum::routes!(routes::photos::mark_photos_mine))
}

/// The face recognition routes (task 0427), built apart so `api_router`'s stack frame stays small
/// enough for a debug-build test thread.
fn faces_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(
            routes::faces::get_faces_component,
            routes::faces::remove_faces_component
        ))
        .routes(utoipa_axum::routes!(routes::faces::enable_faces_component))
        .routes(utoipa_axum::routes!(routes::faces::install_faces_component))
        .routes(utoipa_axum::routes!(routes::faces::list_face_clusters))
        .routes(utoipa_axum::routes!(routes::faces::name_face_cluster))
        .routes(utoipa_axum::routes!(routes::faces::merge_face_clusters))
        .routes(utoipa_axum::routes!(routes::faces::split_face_cluster))
        .routes(utoipa_axum::routes!(routes::faces::reject_faces))
        .routes(utoipa_axum::routes!(routes::faces::search_photos_of_person))
        .routes(utoipa_axum::routes!(routes::faces::get_face_detail))
        .routes(utoipa_axum::routes!(routes::faces::get_face_crop))
}

/// Registers every route once, shared by [`build_router`] (which serves the
/// resulting document at `/api/v1/openapi.json`) and [`openapi_document`]
/// (which the `export-openapi` CLI command uses). Sharing one builder means
/// the served and exported documents can never drift apart.
fn api_router() -> OpenApiRouter<AppState> {
    let mut router = OpenApiRouter::with_openapi(routes::api_doc())
        .routes(utoipa_axum::routes!(routes::health::get_health))
        .routes(utoipa_axum::routes!(
            routes::diagnostics::get_diagnostics,
            routes::diagnostics::record_frontend_diagnostic
        ))
        .routes(utoipa_axum::routes!(routes::events::get_events))
        .routes(utoipa_axum::routes!(routes::uploads::create_upload))
        .routes(utoipa_axum::routes!(routes::uploads::finish_upload))
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(
                    routes::uploads::get_upload,
                    routes::uploads::append_upload_chunk,
                    routes::uploads::abort_upload
                ))
                // One 8 MiB chunk plus headroom; axum's default would refuse anything over 2 MiB.
                .layer(DefaultBodyLimit::max(9 * 1024 * 1024)),
        )
        .routes(utoipa_axum::routes!(
            routes::shares::create_share,
            routes::shares::list_shares
        ))
        .routes(utoipa_axum::routes!(routes::shares::revoke_share))
        .routes(utoipa_axum::routes!(routes::auth::pair_device))
        .routes(utoipa_axum::routes!(routes::auth::issue_media_token))
        .routes(utoipa_axum::routes!(routes::auth::list_devices))
        .routes(utoipa_axum::routes!(routes::auth::revoke_device))
        .routes(utoipa_axum::routes!(
            routes::runtime::get_runtime_capabilities
        ))
        .routes(utoipa_axum::routes!(
            routes::runtime::save_session_credentials
        ))
        .routes(utoipa_axum::routes!(
            routes::name_index::get_name_index,
            routes::name_index::configure_name_index
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::get_semantic_component_capabilities
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::get_semantic_component_status
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::list_semantic_component_profiles
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::create_semantic_component_installation_offer
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::accept_semantic_component_installation_offer
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::pause_semantic_component_indexing
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::resume_semantic_component_indexing
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::create_semantic_component_index_removal_plan
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::confirm_semantic_component_index_removal
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::move_semantic_component_data
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::uninstall_semantic_components
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::install_semantic_component_worker_patch
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::import_semantic_component_local_model
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::plan_semantic_component_model_migration
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::confirm_semantic_component_model_migration
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::checkpoint_semantic_component_model_migration
        ))
        .routes(utoipa_axum::routes!(
            routes::semantic_components::complete_semantic_component_model_migration
        ))
        .merge(semantic_library_router())
        .routes(utoipa_axum::routes!(routes::theme_gaps::gaps))
        .routes(utoipa_axum::routes!(routes::theme_gaps::propose))
        .routes(utoipa_axum::routes!(routes::semantic_vocabulary::list))
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(routes::semantic_vocabulary::import))
                .routes(utoipa_axum::routes!(routes::semantic_vocabulary::inspect))
                // A vocabulary file of 8 MiB, escaped into JSON.
                .layer(DefaultBodyLimit::max(VOCABULARY_BODY_LIMIT)),
        )
        .routes(utoipa_axum::routes!(
            routes::semantic_vocabulary::update_labelling
        ))
        .routes(utoipa_axum::routes!(routes::semantic_vocabulary::export))
        .routes(utoipa_axum::routes!(routes::semantic_vocabulary::attach))
        .routes(utoipa_axum::routes!(routes::semantic_vocabulary::review))
        .routes(utoipa_axum::routes!(routes::semantic_vocabulary::delete))
        .routes(utoipa_axum::routes!(routes::mcp::mcp_server_status))
        .routes(utoipa_axum::routes!(routes::mcp::store_mcp_secret))
        .routes(utoipa_axum::routes!(routes::mcp::discard_mcp_secret))
        .routes(utoipa_axum::routes!(routes::settings::get_settings))
        .routes(utoipa_axum::routes!(
            routes::system_location::get_system_locations
        ))
        .routes(utoipa_axum::routes!(routes::volume::get_volumes))
        .routes(utoipa_axum::routes!(routes::volume::eject_volume))
        .routes(utoipa_axum::routes!(routes::trash::get_trash))
        .routes(utoipa_axum::routes!(routes::trash::restore_trash_items))
        .routes(utoipa_axum::routes!(routes::trash::purge_trash_items))
        .routes(utoipa_axum::routes!(routes::network::get_network_hosts))
        .routes(utoipa_axum::routes!(routes::network::mount_network_host))
        .routes(utoipa_axum::routes!(routes::settings::update_settings))
        .routes(utoipa_axum::routes!(routes::directory::list_directory))
        .routes(utoipa_axum::routes!(routes::directory::refresh_directory))
        .routes(utoipa_axum::routes!(
            routes::directory::list_directory_children
        ))
        .routes(utoipa_axum::routes!(routes::directory::navigate_pane))
        .routes(utoipa_axum::routes!(routes::directory::get_entry_metadata))
        .routes(utoipa_axum::routes!(
            routes::directory::set_directory_watches
        ))
        .routes(utoipa_axum::routes!(routes::directory::set_pane_activity))
        .routes(utoipa_axum::routes!(routes::files::read_file_range))
        .routes(utoipa_axum::routes!(routes::files::resolve_metadata_tokens))
        .routes(utoipa_axum::routes!(routes::files::read_image_metadata))
        .routes(utoipa_axum::routes!(routes::attributes::inspect_attributes))
        .routes(utoipa_axum::routes!(
            routes::attributes::preview_attribute_change
        ))
        .routes(utoipa_axum::routes!(routes::split::inspect_split_set))
        .routes(utoipa_axum::routes!(routes::hydration::download_entry))
        .routes(utoipa_axum::routes!(routes::hydration::free_local_space))
        .routes(utoipa_axum::routes!(routes::hydration::keep_downloaded))
        .routes(utoipa_axum::routes!(
            routes::settings_bundle::export_settings
        ))
        .routes(utoipa_axum::routes!(
            routes::settings_bundle::preview_settings_import
        ))
        .routes(utoipa_axum::routes!(
            routes::settings_bundle::import_settings
        ))
        .routes(utoipa_axum::routes!(
            routes::settings_bundle::list_settings_backups
        ))
        .routes(utoipa_axum::routes!(
            routes::settings_bundle::restore_settings_backup
        ))
        .routes(utoipa_axum::routes!(routes::files::read_audio_tags))
        .routes(utoipa_axum::routes!(
            routes::document_preview::read_font_info
        ))
        .routes(utoipa_axum::routes!(
            routes::document_preview::read_certificates
        ))
        .routes(utoipa_axum::routes!(routes::document_preview::read_mail))
        .routes(utoipa_axum::routes!(
            routes::document_preview::read_executable
        ))
        .routes(utoipa_axum::routes!(routes::files::extract_audio_cover))
        .routes(utoipa_axum::routes!(routes::files::read_image_gps))
        .routes(utoipa_axum::routes!(routes::files::read_image_summaries))
        .routes(utoipa_axum::routes!(routes::files::read_photo_culling))
        .routes(utoipa_axum::routes!(routes::files::read_geo_file))
        .routes(utoipa_axum::routes!(routes::files::parse_geo_text))
        .routes(utoipa_axum::routes!(routes::files::preview_geo_conversion))
        .routes(utoipa_axum::routes!(routes::automation_rule::list_rules))
        .routes(utoipa_axum::routes!(routes::automation_rule::save_rule))
        .routes(utoipa_axum::routes!(routes::automation_rule::delete_rule))
        .routes(utoipa_axum::routes!(routes::automation_rule::import_rules))
        .routes(utoipa_axum::routes!(routes::automation_rule::dry_run_rule))
        .routes(utoipa_axum::routes!(routes::automation_rule::rule_activity))
        .routes(utoipa_axum::routes!(routes::recipe::list_recipes))
        .routes(utoipa_axum::routes!(routes::recipe::save_recipe))
        .routes(utoipa_axum::routes!(routes::recipe::delete_recipe))
        .routes(utoipa_axum::routes!(routes::recipe::import_recipes))
        .routes(utoipa_axum::routes!(routes::recipe::preview_recipe))
        .routes(utoipa_axum::routes!(routes::recipe::run_recipe))
        .routes(utoipa_axum::routes!(routes::recipe::get_recipe_run))
        .routes(utoipa_axum::routes!(routes::recipe::cancel_recipe_run))
        .routes(utoipa_axum::routes!(routes::files::convert_geo_text))
        .routes(utoipa_axum::routes!(routes::files::preview_geo_minify))
        .routes(utoipa_axum::routes!(routes::media::stream_media))
        .routes(utoipa_axum::routes!(routes::video::describe_video))
        .routes(utoipa_axum::routes!(routes::video::read_video_subtitle))
        .routes(utoipa_axum::routes!(routes::video::stream_video_segment))
        .routes(utoipa_axum::routes!(routes::media::download_file))
        .routes(utoipa_axum::routes!(routes::download_zip::download_zip))
        .routes(utoipa_axum::routes!(routes::map::get_map_tile))
        .routes(utoipa_axum::routes!(routes::map::geocode_places))
        .routes(utoipa_axum::routes!(routes::files::open_docx_preview))
        .routes(utoipa_axum::routes!(
            routes::files::read_docx_preview_resource
        ))
        .routes(utoipa_axum::routes!(routes::files::close_docx_preview))
        .routes(utoipa_axum::routes!(routes::files::open_pptx_preview))
        .routes(utoipa_axum::routes!(routes::files::read_pptx_preview_pdf))
        .routes(utoipa_axum::routes!(routes::files::close_pptx_preview))
        .routes(utoipa_axum::routes!(routes::files::open_structured_view))
        .routes(utoipa_axum::routes!(routes::files::structured_view_status))
        .routes(utoipa_axum::routes!(routes::files::update_structured_view))
        .routes(utoipa_axum::routes!(routes::files::read_structured_rows))
        .routes(utoipa_axum::routes!(
            routes::files::read_structured_json_window
        ))
        .routes(utoipa_axum::routes!(routes::files::search_structured_rows))
        .routes(utoipa_axum::routes!(routes::files::close_structured_view))
        .routes(utoipa_axum::routes!(routes::files::open_sqlite_view))
        .routes(utoipa_axum::routes!(routes::files::query_sqlite_view))
        .routes(utoipa_axum::routes!(routes::files::close_sqlite_view))
        .routes(utoipa_axum::routes!(routes::files::load_editable_file))
        .routes(utoipa_axum::routes!(routes::calculator::calculate))
        .routes(utoipa_axum::routes!(routes::new_files::create_favicon))
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(
                    routes::new_files::create_file_with_content
                ))
                // A 20 MiB file as base64; axum's default would refuse over 2 MiB.
                .layer(DefaultBodyLimit::max(28 * 1024 * 1024)),
        )
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(routes::files::save_editable_file))
                // The whole document; axum's default would refuse anything over 2 MiB.
                .layer(DefaultBodyLimit::max(body_limit::EDITOR_SAVE_BODY_BYTES)),
        )
        .routes(utoipa_axum::routes!(routes::files::search_in_file))
        .routes(utoipa_axum::routes!(routes::files::calculate_folder_size))
        .routes(utoipa_axum::routes!(routes::files::archive_summary))
        .routes(utoipa_axum::routes!(routes::files::previous_versions))
        .routes(utoipa_axum::routes!(routes::files::create_share_link))
        .routes(utoipa_axum::routes!(
            routes::files::restore_previous_version
        ))
        .routes(utoipa_axum::routes!(
            routes::files::save_previous_version_copy
        ))
        .routes(utoipa_axum::routes!(routes::files::open_previous_version))
        .routes(utoipa_axum::routes!(routes::files::validate_rename_batch))
        .routes(utoipa_axum::routes!(routes::files::scan_disk_usage))
        .routes(utoipa_axum::routes!(routes::files::cancel_disk_usage))
        .routes(utoipa_axum::routes!(routes::files::save_disk_usage_scan))
        .routes(utoipa_axum::routes!(
            routes::files::list_saved_disk_usage_scans
        ))
        .routes(utoipa_axum::routes!(
            routes::files::delete_saved_disk_usage_scan
        ))
        .routes(utoipa_axum::routes!(routes::files::compare_disk_usage_scan))
        .routes(utoipa_axum::routes!(routes::files::get_file_git_history))
        .routes(utoipa_axum::routes!(routes::files::get_git_repository))
        .routes(utoipa_axum::routes!(routes::files::switch_git_branch))
        .routes(utoipa_axum::routes!(routes::git::get_git_file_diff))
        .routes(utoipa_axum::routes!(routes::git::stage_git_files))
        .routes(utoipa_axum::routes!(routes::git::discard_git_changes))
        .routes(utoipa_axum::routes!(routes::git::get_git_staged_changes))
        .routes(utoipa_axum::routes!(routes::files::get_file_tags))
        .routes(utoipa_axum::routes!(routes::files::assign_file_tag))
        .routes(utoipa_axum::routes!(routes::files::list_file_tags))
        .routes(utoipa_axum::routes!(routes::files::create_file_tag))
        .routes(utoipa_axum::routes!(routes::files::update_file_tag))
        .routes(utoipa_axum::routes!(routes::files::delete_file_tag))
        .routes(utoipa_axum::routes!(routes::files::cache_archive_password))
        .routes(utoipa_axum::routes!(
            routes::files::use_remembered_archive_password
        ))
        .routes(utoipa_axum::routes!(routes::files::list_archive_edits))
        .routes(utoipa_axum::routes!(routes::files::resolve_archive_edit))
        .routes(utoipa_axum::routes!(
            routes::application_uninstall::discover_application_uninstall_candidates
        ))
        .routes(utoipa_axum::routes!(
            routes::application_uninstall::remove_application_dock_icon
        ))
        .routes(utoipa_axum::routes!(routes::icons::get_file_icon))
        .routes(utoipa_axum::routes!(
            routes::thumbnails::get_thumbnail,
            routes::thumbnails::clear_thumbnail_cache
        ))
        .routes(utoipa_axum::routes!(
            routes::renditions::get_image_rendition
        ))
        .routes(utoipa_axum::routes!(
            routes::extended_attributes::get_finder_tags
        ))
        .routes(utoipa_axum::routes!(
            routes::extended_attributes::set_finder_tags
        ))
        .routes(utoipa_axum::routes!(
            routes::extended_attributes::get_spotlight_comment
        ))
        .routes(utoipa_axum::routes!(
            routes::extended_attributes::set_spotlight_comment
        ))
        .routes(utoipa_axum::routes!(routes::search::start_search))
        .routes(utoipa_axum::routes!(routes::search::cancel_search))
        .routes(utoipa_axum::routes!(routes::comparison::start_comparison))
        .routes(utoipa_axum::routes!(routes::comparison::get_comparison))
        .routes(utoipa_axum::routes!(routes::comparison::cancel_comparison))
        .routes(utoipa_axum::routes!(routes::comparison::generate_sync_plan))
        .routes(utoipa_axum::routes!(routes::comparison::apply_sync_plan))
        .routes(utoipa_axum::routes!(routes::comparison::diff_files))
        .routes(utoipa_axum::routes!(routes::comparison::diff_rows))
        .routes(utoipa_axum::routes!(routes::comparison::close_diff))
        .routes(utoipa_axum::routes!(routes::checksum::start_checksums))
        .routes(utoipa_axum::routes!(routes::checksum::get_checksums))
        .routes(utoipa_axum::routes!(routes::checksum::cancel_checksums))
        .routes(utoipa_axum::routes!(routes::checksum::render_checksum_file))
        .routes(utoipa_axum::routes!(routes::checksum::save_checksum_file))
        .routes(utoipa_axum::routes!(routes::checksum::verify_checksum_file))
        .routes(utoipa_axum::routes!(routes::checksum::start_duplicate_scan))
        .routes(utoipa_axum::routes!(
            routes::music_duplicates::start_music_duplicate_scan
        ))
        .routes(utoipa_axum::routes!(
            routes::music_duplicates::get_music_duplicate_scan
        ))
        .routes(utoipa_axum::routes!(
            routes::music_duplicates::cancel_music_duplicate_scan
        ))
        .routes(utoipa_axum::routes!(
            routes::link_doctor::start_link_doctor_scan
        ))
        .routes(utoipa_axum::routes!(
            routes::link_doctor::get_link_doctor_scan
        ))
        .routes(utoipa_axum::routes!(
            routes::link_doctor::cancel_link_doctor_scan
        ))
        .routes(utoipa_axum::routes!(
            routes::link_doctor::find_link_replacements
        ))
        .routes(utoipa_axum::routes!(routes::photos::start_photo_job))
        .routes(utoipa_axum::routes!(routes::photos::estimate_photo_job))
        .routes(utoipa_axum::routes!(routes::photos::get_photo_job))
        .routes(utoipa_axum::routes!(routes::photos::get_photo_job_failures))
        .routes(utoipa_axum::routes!(routes::photos::cancel_photo_job))
        .routes(utoipa_axum::routes!(routes::photos::get_photo_record))
        .routes(utoipa_axum::routes!(routes::photos::get_photo_briefs))
        .routes(utoipa_axum::routes!(routes::photos::get_photo_clusters))
        .routes(utoipa_axum::routes!(routes::photos::exclude_photo_folder))
        .routes(utoipa_axum::routes!(routes::photos::get_photo_orphans))
        .routes(utoipa_axum::routes!(
            routes::photos::preview_photo_write_back
        ))
        .routes(utoipa_axum::routes!(routes::photos::start_photo_write_back))
        .routes(utoipa_axum::routes!(
            routes::photos::reset_reused_photo_captions
        ))
        .routes(utoipa_axum::routes!(routes::photos::search_photos))
        .merge(faces_router())
        .merge(photo_source_router())
        .routes(utoipa_axum::routes!(
            routes::folder_views::forget_folder_view
        ))
        .routes(utoipa_axum::routes!(routes::watched_folders::manage))
        .routes(utoipa_axum::routes!(routes::snapshots::start_snapshot_job))
        .routes(utoipa_axum::routes!(routes::snapshots::get_snapshot_job))
        .routes(utoipa_axum::routes!(routes::snapshots::cancel_snapshot_job))
        .routes(utoipa_axum::routes!(routes::checksum::get_duplicate_scan))
        .routes(utoipa_axum::routes!(
            routes::checksum::cancel_duplicate_scan
        ))
        .routes(utoipa_axum::routes!(routes::workspace::list_workspaces))
        .routes(utoipa_axum::routes!(routes::workspace::start_workspace))
        .routes(utoipa_axum::routes!(routes::operation::list_operations))
        .routes(utoipa_axum::routes!(
            routes::operation::list_interrupted_transfers
        ))
        .routes(utoipa_axum::routes!(
            routes::operation::restart_interrupted_transfer
        ))
        .routes(utoipa_axum::routes!(
            routes::operation::discard_interrupted_transfer
        ))
        .routes(utoipa_axum::routes!(routes::operation::start_operation))
        .routes(utoipa_axum::routes!(
            routes::operation::get_operation_companions
        ))
        .routes(utoipa_axum::routes!(routes::operation::get_link_options))
        .routes(utoipa_axum::routes!(
            routes::operation::find_transfer_conflicts
        ))
        .routes(utoipa_axum::routes!(routes::operation::resolve_link_target))
        .routes(utoipa_axum::routes!(routes::operation::get_operation))
        .routes(utoipa_axum::routes!(routes::operation::cancel_operation))
        .routes(utoipa_axum::routes!(routes::operation::undo_operation))
        .routes(utoipa_axum::routes!(routes::operation::pause_operation))
        .routes(utoipa_axum::routes!(routes::operation::resume_operation))
        .routes(utoipa_axum::routes!(
            routes::operation::resolve_operation_conflict
        ))
        .routes(utoipa_axum::routes!(routes::action::list_actions))
        .routes(utoipa_axum::routes!(routes::action::invoke_action))
        .routes(utoipa_axum::routes!(routes::plugin::list_plugins))
        .routes(utoipa_axum::routes!(routes::plugin::list_file_templates))
        .routes(utoipa_axum::routes!(routes::notes::get_notes_setup))
        .routes(utoipa_axum::routes!(routes::notes::set_notes_root))
        .routes(utoipa_axum::routes!(routes::notes::search_notes))
        .routes(utoipa_axum::routes!(routes::notes::list_notes))
        .routes(utoipa_axum::routes!(routes::notes::read_note))
        .routes(utoipa_axum::routes!(
            routes::notes::get_notes_preferences,
            routes::notes::set_notes_preferences
        ))
        .routes(utoipa_axum::routes!(routes::notes::note_backlinks))
        .routes(utoipa_axum::routes!(routes::notes::preview_note_rename))
        .routes(utoipa_axum::routes!(routes::notes::rename_note))
        .routes(utoipa_axum::routes!(routes::notes::open_daily_note))
        .routes(utoipa_axum::routes!(routes::notes::capture_note))
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(routes::notes::save_note_attachment))
                // A 10 MiB image as base64; axum's default would refuse over 2 MiB.
                .layer(DefaultBodyLimit::max(15 * 1024 * 1024)),
        )
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::get_encrypted_folders
        ))
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::inspect_encrypted_folder
        ))
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::unlock_encrypted_folder
        ))
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::create_encrypted_folder
        ))
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::change_encrypted_folder_passphrase
        ))
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::lock_encrypted_folder
        ))
        .routes(utoipa_axum::routes!(
            routes::encrypted_folders::set_encrypted_folder_settings
        ))
        .routes(utoipa_axum::routes!(routes::vault::get_vault_status))
        .routes(utoipa_axum::routes!(routes::vault::lock_vault))
        .routes(utoipa_axum::routes!(routes::vault::create_vault))
        .routes(utoipa_axum::routes!(routes::vault::probe_vault_file))
        .routes(utoipa_axum::routes!(routes::vault::unlock_vault))
        .routes(utoipa_axum::routes!(routes::vault::set_vault_settings))
        .routes(utoipa_axum::routes!(routes::vault::reload_vault))
        .routes(utoipa_axum::routes!(routes::vault::search_vault_items))
        .routes(utoipa_axum::routes!(routes::vault::get_vault_item))
        .routes(utoipa_axum::routes!(routes::vault::save_vault_item))
        .routes(utoipa_axum::routes!(routes::vault::delete_vault_item))
        .routes(utoipa_axum::routes!(routes::vault::reveal_vault_secret))
        .routes(utoipa_axum::routes!(
            routes::vault::set_vault_recovery_code_used
        ))
        .routes(utoipa_axum::routes!(routes::vault::get_vault_totp_code))
        .routes(utoipa_axum::routes!(routes::vault::generate_vault_password))
        .routes(utoipa_axum::routes!(routes::vault::change_vault_password))
        .routes(utoipa_axum::routes!(
            routes::vault::unlock_vault_with_keychain
        ))
        .routes(utoipa_axum::routes!(routes::vault::set_vault_keychain))
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(routes::vault::preview_vault_import))
                .routes(utoipa_axum::routes!(routes::vault::import_into_vault))
                // The export's text, up to 8 MiB, as a JSON string.
                .layer(DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
        .routes(utoipa_axum::routes!(routes::plugin::enable_plugin))
        .routes(utoipa_axum::routes!(routes::plugin::disable_plugin))
        .routes(utoipa_axum::routes!(routes::plugin::get_plugin_logs))
        .routes(utoipa_axum::routes!(routes::plugin::render_plugin_preview))
        .routes(utoipa_axum::routes!(
            routes::plugin::get_plugin_icon_theme_asset
        ))
        .routes(utoipa_axum::routes!(routes::workspace::create_workspace))
        .routes(utoipa_axum::routes!(routes::workspace::get_workspace))
        .routes(utoipa_axum::routes!(routes::workspace::delete_workspace))
        .routes(utoipa_axum::routes!(routes::workspace::open_workspace))
        .routes(utoipa_axum::routes!(
            routes::workspace::apply_workspace_command
        ))
        .routes(utoipa_axum::routes!(routes::connection::list_connections))
        .routes(utoipa_axum::routes!(routes::connection::create_connection))
        .routes(utoipa_axum::routes!(routes::connection::get_connection))
        .routes(utoipa_axum::routes!(routes::connection::update_connection))
        .routes(utoipa_axum::routes!(routes::connection::delete_connection))
        .routes(utoipa_axum::routes!(routes::connection::connect_connection))
        .routes(utoipa_axum::routes!(
            routes::connection::disconnect_connection
        ))
        .routes(utoipa_axum::routes!(routes::connection::test_connection))
        .routes(utoipa_axum::routes!(routes::connection::probe_ssh_host_key))
        .routes(utoipa_axum::routes!(
            routes::connection::accept_ssh_host_key
        ))
        .routes(utoipa_axum::routes!(routes::connection::answer_ssh_prompt))
        .routes(utoipa_axum::routes!(
            routes::connection::preview_ssh_config_import
        ))
        .routes(utoipa_axum::routes!(routes::connection::import_ssh_config))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::list_llm_profile_presets
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::llm_discovery_status
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::detect_local_llm_servers
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::choose_llm_discovery
        ))
        .routes(utoipa_axum::routes!(routes::llm_profile::list_llm_profiles))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::create_llm_profile
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::update_llm_profile
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::delete_llm_profile
        ))
        .routes(utoipa_axum::routes!(routes::llm_profile::clone_llm_profile))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::export_llm_profile
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::activate_llm_profile
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::grant_llm_profile_consent
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::classify_llm_endpoint
        ))
        .routes(utoipa_axum::routes!(routes::llm_profile::list_llm_roles))
        .routes(utoipa_axum::routes!(routes::llm_profile::set_llm_role))
        .routes(utoipa_axum::routes!(routes::llm_profile::clear_llm_role))
        .routes(utoipa_axum::routes!(routes::llm_profile::test_llm_profile))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::discover_llm_profile_models
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::discover_llm_profile_draft_models
        ))
        .routes(utoipa_axum::routes!(
            routes::llm_profile::discover_llm_profile_draft_model_limits
        ))
        .routes(utoipa_axum::routes!(
            routes::document_summary::preview_document_summary
        ))
        .routes(utoipa_axum::routes!(
            routes::document_summary::generate_document_summary
        ))
        .routes(utoipa_axum::routes!(
            routes::document_summary::get_document_summary
        ))
        .merge(corpus_themes_router())
        .routes(utoipa_axum::routes!(routes::rag::preview_rag))
        .routes(utoipa_axum::routes!(routes::rag::generate_rag_answer))
        .routes(utoipa_axum::routes!(routes::rag::save_rag_conversation))
        .routes(utoipa_axum::routes!(
            routes::rag::list_saved_rag_conversations
        ))
        .routes(utoipa_axum::routes!(routes::rag::delete_rag_conversation))
        .routes(utoipa_axum::routes!(routes::rag::resolve_rag_citation))
        .routes(utoipa_axum::routes!(
            routes::knowledge::get_knowledge_capabilities
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::list_knowledge_roots
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::parse_knowledge_query
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::plan_knowledge_search
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::execute_knowledge_search
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::cancel_knowledge_search
        ))
        .routes(utoipa_axum::routes!(
            routes::file_assistant::stream_file_assistant_reply
        ))
        .routes(utoipa_axum::routes!(
            routes::file_assistant::cancel_file_assistant_reply
        ))
        .routes(utoipa_axum::routes!(routes::chat::list_chat_conversations))
        .routes(utoipa_axum::routes!(routes::chat::create_chat_conversation))
        .routes(utoipa_axum::routes!(routes::chat::get_chat_conversation))
        .routes(utoipa_axum::routes!(routes::chat::rename_chat_conversation))
        .routes(utoipa_axum::routes!(routes::chat::delete_chat_conversation))
        .routes(utoipa_axum::routes!(routes::chat::fork_chat_conversation))
        .routes(utoipa_axum::routes!(routes::chat::rewind_chat_conversation))
        .routes(utoipa_axum::routes!(routes::chat::list_agent_checkpoints))
        .routes(utoipa_axum::routes!(routes::chat::get_agent_friction))
        .routes(utoipa_axum::routes!(
            routes::chat::list_agent_lessons,
            routes::chat::remember_agent_lesson
        ))
        .routes(utoipa_axum::routes!(routes::chat::set_agent_lesson_status))
        .routes(utoipa_axum::routes!(routes::chat::delete_agent_lesson))
        .routes(utoipa_axum::routes!(routes::chat::rewind_agent_files))
        .routes(utoipa_axum::routes!(routes::chat::list_chat_skills))
        .routes(utoipa_axum::routes!(routes::chat::list_chat_files))
        .merge(
            OpenApiRouter::new()
                .routes(utoipa_axum::routes!(routes::chat::stream_chat_reply))
                // The image budget is 4 MiB decoded. Allow its base64 and the text fields.
                .layer(DefaultBodyLimit::max(6 * 1024 * 1024)),
        )
        .routes(utoipa_axum::routes!(routes::chat::cancel_chat_reply))
        .routes(utoipa_axum::routes!(routes::chat::decide_file_approval))
        .routes(utoipa_axum::routes!(
            routes::image_prompts::list_image_prompts,
            routes::image_prompts::save_image_prompt
        ))
        .routes(utoipa_axum::routes!(
            routes::image_prompts::delete_image_prompt
        ))
        .routes(utoipa_axum::routes!(
            routes::toolbar_layout::get_toolbar_layout,
            routes::toolbar_layout::save_toolbar_layout,
            routes::toolbar_layout::reset_toolbar_layout
        ))
        .routes(utoipa_axum::routes!(
            routes::image_generation::generate_images
        ))
        .routes(utoipa_axum::routes!(
            routes::image_generation::cancel_image_generation
        ))
        .routes(utoipa_axum::routes!(
            routes::image_generation::image_generation_progress
        ))
        .routes(utoipa_axum::routes!(
            routes::image_generation::generated_image_bytes
        ))
        .routes(utoipa_axum::routes!(
            routes::image_generation::save_generated_image
        ))
        .routes(utoipa_axum::routes!(
            routes::image_generation::discard_image_batch
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::resolve_knowledge_source
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::generate_knowledge_answer
        ))
        .routes(utoipa_axum::routes!(
            routes::knowledge::cancel_knowledge_answer
        ))
        .routes(utoipa_axum::routes!(
            routes::onedrive_authorization::list_onedrive_drives
        ))
        .routes(utoipa_axum::routes!(
            routes::onedrive_authorization::begin_onedrive_authorization
        ))
        .routes(utoipa_axum::routes!(
            routes::onedrive_authorization::get_onedrive_authorization_attempt
        ))
        .routes(utoipa_axum::routes!(
            routes::onedrive_authorization::cancel_onedrive_authorization
        ));
    // Utoipa 6 omits empty descriptions, but OpenAPI 3.1 requires them on responses.
    for path in router.get_openapi_mut().paths.paths.values_mut() {
        for operation in [
            &mut path.get,
            &mut path.put,
            &mut path.post,
            &mut path.delete,
            &mut path.options,
            &mut path.head,
            &mut path.patch,
            &mut path.trace,
        ]
        .into_iter()
        .flatten()
        {
            for (status, response) in &mut operation.responses.responses {
                if let utoipa::openapi::RefOr::T(response) = response
                    && response.description.is_empty()
                {
                    response.description = axum::http::StatusCode::from_bytes(status.as_bytes())
                        .ok()
                        .and_then(|status| status.canonical_reason())
                        .unwrap_or("Response")
                        .to_owned();
                }
            }
        }
    }
    router
}

/// Builds the OpenAPI document without constructing application state or
/// binding a port (task 0009).
pub fn openapi_document() -> utoipa::openapi::OpenApi {
    api_router().into_openapi()
}

/// Builds the Axum [`Router`] for the given configuration.
///
/// Wires tracing, request-size limits, CORS, request correlation ids and the
/// OpenAPI/Swagger routes (spec §8, §9, §22, §30). Handlers only translate a
/// request into a [`FileManagerService`] call and back into a DTO; no
/// filesystem logic lives in this crate (spec §3 rule 2).
pub fn build_router(config: &ServerConfig) -> Router {
    build_router_with_service(config, build_service(config))
}

/// Builds the application service the server runs on. A host that wants to stop the service's
/// background work (the MCP tool servers) when it shuts down keeps the handle and builds the router
/// with [`build_router_with_service`].
pub fn build_service(config: &ServerConfig) -> Arc<FileManagerService> {
    // Browser clients browse the server process's filesystem, so discovery and
    // platform actions describe that machine rather than the browser device.
    let service = FileManagerService::from_config(
        fm_application::ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            config.workspace_directory.clone(),
            config.settings_directory.clone(),
        )
        .events(EventBus::default())
        .platform(platform::build_platform_adapter())
        .credential_store(
            credentials::build_credential_store(
                config.credential_storage,
                &config.settings_directory,
            )
            .unwrap_or_else(|error| panic!("{error}")),
        )
        .search_accelerator(platform::build_search_accelerator()),
    );
    let service = match config.semantic_desktop_attachment() {
        Ok(Some(attachment)) => service.with_attached_desktop_semantic_library(
            &attachment.profile_directory,
            attachment.accessible_roots,
        ),
        Ok(None) => service,
        Err(error) => {
            // `main` refuses to start; a library caller still fails closed.
            tracing::error!(%error, "refusing the semantic desktop attachment");
            service
        }
    };
    Arc::new(service)
}

/// Builds the Axum router around an existing application service.
///
/// Hosts and integration tests can use this to share one event bus with
/// non-HTTP adapters while keeping all application logic in `fm-application`.
pub fn build_router_with_service(
    config: &ServerConfig,
    service: Arc<FileManagerService>,
) -> Router {
    build_router_with_service_and_session(config, service, DevelopmentSession::new())
}

/// Handle for ending the explicit local development session.
#[derive(Clone)]
pub struct DevelopmentSession {
    cancellation: CancellationToken,
}

impl DevelopmentSession {
    /// Creates a live development session.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cancellation: CancellationToken::new(),
        }
    }

    /// Ends the session and closes every attached event stream.
    pub fn end(&self) {
        self.cancellation.cancel();
    }
}

impl Default for DevelopmentSession {
    fn default() -> Self {
        Self::new()
    }
}

/// Selects the single semantic principal every request is served as.
///
/// A validated desktop attachment serves the desktop's device-local library,
/// which only the device principal may read; everything else is served as
/// the operator-configured server principal.
fn semantic_access_context(
    config: &ServerConfig,
) -> fm_application::semantic_library::SemanticAccessContext {
    use fm_application::semantic_library::SemanticAccessContext;
    if matches!(config.semantic_desktop_attachment(), Ok(Some(_))) {
        return SemanticAccessContext::Host;
    }
    SemanticAccessContext::server(
        config.semantic_library_tenant_id.clone(),
        config.semantic_library_user_id.clone(),
    )
    .unwrap_or(SemanticAccessContext::Anonymous)
}

/// Builds a router with a controllable local development session.
pub fn build_router_with_service_and_session(
    config: &ServerConfig,
    service: Arc<FileManagerService>,
    session: DevelopmentSession,
) -> Router {
    build_router_with_auth(
        config,
        service,
        session,
        Arc::new(auth::session_manager_for(config)),
    )
}

/// The configured roots plus, when access is restricted at all, the folder this server downloads
/// earlier versions into, so that the viewer can read them.
fn readable_roots(roots: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut readable = roots.to_vec();
    if !readable.is_empty() {
        let opened = fm_application::opened_versions_directory();
        match std::fs::create_dir_all(&opened) {
            Ok(()) => readable.push(opened),
            Err(error) => tracing::warn!(%error, "earlier versions cannot be opened"),
        }
    }
    readable
}

/// Builds a router around a session manager the caller keeps, so the host can print the pairing
/// code of the very manager that serves the requests (task 0521).
pub fn build_router_with_auth(
    config: &ServerConfig,
    service: Arc<FileManagerService>,
    session: DevelopmentSession,
    session_manager: Arc<auth::SessionManager>,
) -> Router {
    let roots = config.roots.clone();
    service.set_automation_access(move |location| {
        accessible_roots::validate_location(location, &roots).is_ok()
    });
    service.start_automation();
    let roots = config.roots.clone();
    service.set_watched_folder_access(move |location| {
        accessible_roots::validate_location(location, &roots).is_ok()
    });
    service.start_watched_folder_worker();
    let state = AppState {
        service,
        cors_allowed_origins: Arc::from(config.cors_allowed_origins.clone()),
        session_end: session.cancellation,
        error_buffer: fm_application::diagnostics::DiagnosticErrorBuffer::default(),
        connection_state: state::ConnectionState::new(),
        session_manager,
        accessible_roots: readable_roots(&config.roots).into(),
        secure_transport: config.bind_address.to_canonical().is_loopback() || config.tls_enabled,
        mutation_limiter: rate_limit::build_limiter(config.max_mutations_per_second),
        uploads: Arc::new(uploads::UploadStaging::new(
            config.settings_directory.join("uploads"),
        )),
        semantic_access: Arc::new(semantic_access_context(config)),
        terminal: config.terminal_enabled().then(|| {
            let wrappers = fm_terminal::wrapper_dir(&config.settings_directory);
            Arc::new(
                fm_terminal::TerminalRegistry::with_wrapper_dir(wrappers)
                    .with_limits(routes::terminal::LIMITS),
            )
        }),
        terminal_sockets: Arc::new(tokio::sync::Semaphore::new(routes::terminal::MAX_SOCKETS)),
        shares: Arc::default(),
        event_presence: Arc::default(),
    };

    let (router, api) = api_router().split_for_parts();
    let router = router
        // A WebSocket, so it is not part of the OpenAPI document. HTTP/2 upgrades use CONNECT.
        .route(
            "/api/v1/terminal",
            axum::routing::any(routes::terminal::connect),
        )
        // Web pages for whoever holds a shared link, so not part of the API document either.
        .route(
            "/api/v1/shared/{token}/",
            axum::routing::get(routes::shares::shared_page),
        )
        .route(
            "/api/v1/shared/{token}/{number}",
            axum::routing::get(routes::shares::shared_download),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            rate_limit::limit_mutations,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ))
        .with_state(state);

    // Each `Router::layer` call re-erases the response body back to
    // `axum::body::Body`, so layers that change the body type (like the
    // request-size limit) must be applied as separate calls rather than
    // composed into one `tower::ServiceBuilder` ahead of `CorsLayer`, which
    // requires a `Default` response body.
    let request_id_and_trace = ServiceBuilder::new()
        .set_x_request_id(MakeRequestUuid)
        .layer(TraceLayer::new_for_http().make_span_with(trace_span))
        .propagate_x_request_id();

    router
        .merge(SwaggerUi::new("/api/v1/docs").url("/api/v1/openapi.json", api))
        .fallback(error::not_found)
        .layer(axum::middleware::from_fn_with_state(
            body_limit::BodyLimits::new(config),
            body_limit::limit_request_body,
        ))
        .layer(request_id_and_trace)
        .layer(cors_layer(config))
        .layer(axum::middleware::from_fn(security::response_headers))
        .layer(axum::middleware::from_fn_with_state(
            security::AllowedHosts::new(config),
            security::require_allowed_host,
        ))
}

/// Builds a `tracing` span for each request, carrying the correlation id set
/// by [`MakeRequestUuid`] and the request duration/status recorded by
/// `TraceLayer`'s default callbacks (spec §30). Additional context fields
/// (operation_id, workspace_id, plugin_id, provider_id) may be recorded by
/// handlers as they become known during request processing.
fn trace_span(request: &axum::http::Request<axum::body::Body>) -> tracing::Span {
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .and_then(|id| id.header_value().to_str().ok())
        .unwrap_or("unknown");

    tracing::info_span!(
        "http_request",
        method = %request.method(),
        uri = %auth::redact_uri(request.uri()),
        request_id,
        operation_id = tracing::field::Empty,
        workspace_id = tracing::field::Empty,
        plugin_id = tracing::field::Empty,
        provider_id = tracing::field::Empty,
        duration_ms = tracing::field::Empty,
        result = tracing::field::Empty,
    )
}

/// Builds the CORS layer from the configured allow-list. An empty allow-list
/// blocks every cross-origin request; a wildcard origin is never used (spec
/// §22).
fn cors_layer(config: &ServerConfig) -> CorsLayer {
    let origins: Vec<HeaderValue> = config
        .cors_allowed_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect();

    CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([
            axum::http::header::CONTENT_TYPE,
            HeaderName::from_static("idempotency-key"),
        ])
}

#[cfg(test)]
mod semantic_access_tests {
    use fm_application::semantic_library::SemanticAccessContext;

    use super::*;

    #[test]
    fn only_a_validated_desktop_attachment_serves_the_device_principal() {
        let profile = tempfile::tempdir().expect("tempdir");
        let server = ServerConfig::default();
        assert_eq!(
            semantic_access_context(&server),
            SemanticAccessContext::server("private", "administrator").unwrap()
        );
        let attached = ServerConfig {
            semantic_desktop_profile: Some(profile.path().to_path_buf()),
            ..ServerConfig::default()
        };
        assert_eq!(
            semantic_access_context(&attached),
            SemanticAccessContext::Host
        );
        let unauthenticated = ServerConfig {
            dev_mode_auth_disabled: true,
            ..attached
        };
        assert_ne!(
            semantic_access_context(&unauthenticated),
            SemanticAccessContext::Host
        );
    }
}

#[cfg(test)]
mod readable_roots_tests {
    use super::readable_roots;

    #[test]
    fn opened_versions_are_readable_only_when_access_is_restricted() {
        assert!(readable_roots(&[]).is_empty());

        let root = std::env::temp_dir();
        let readable = readable_roots(std::slice::from_ref(&root));

        assert_eq!(
            readable,
            [root, fm_application::opened_versions_directory()]
        );
    }
}
