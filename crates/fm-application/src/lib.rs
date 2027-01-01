//! Application services (specification §7).
//!
//! `FileManagerService` exposes methods corresponding to user intentions -
//! navigate, start an operation, invoke an action - rather than raw filesystem
//! primitives. Both the Axum host and the Tauri host are thin adapters over
//! this crate, which is what guarantees the two behave identically.

pub use fm_credentials::SECRET_ENVIRONMENT_VARIABLES;
pub use fm_knowledge::cases;
pub use fm_knowledge::labelling;
pub use fm_knowledge::stance;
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
pub use fm_settings::data_dirs;
mod automation;
mod calculator;
mod error;
/// MIME type of generated thumbnail bytes (PNG for icons, JPEG otherwise).
pub use fm_archive::archive_container;
pub use fm_metadata::thumbnail_content_type;
pub use media::map_tiles::MapTile;
pub use media::preview::{
    ReducedImage, ReducedImageSource, read_reduced_image, reduced_image_support,
};
mod agent;
mod encrypted_folders;
mod files;
mod media;
mod operations;
mod photos;
mod remote;
mod semantic_host;
mod service;
mod service_config;
mod settings;
mod vault;
pub use vault::{KeyStoreError, VaultKeyStore};
pub mod workspace;
pub use agent::headless;
pub use agent::image_generation;
pub use agent::image_generation_transport;
pub use agent::llm_profiles;
pub use agent::model_thinking;
pub use files::download_tree;
pub use files::previous_versions::opened_versions_directory;
pub use media::media_stream;
pub use media::video::VideoSegmentRequest;
pub use photos::caption::{
    CAPTION_EDGE, CAPTION_STAGE, CaptionError, CaptionReply, CaptionRequest, CaptionStage,
    LlmCaptionModel, PhotoCaptionModel, VisionProfileSource, known_people,
};
pub use photos::estimate::{EstimateBasis, MAX_ESTIMATE_PHOTOS, PhotoEstimate};
pub use photos::faces::cluster::{
    ClusterPlan, FaceState, MIN_SIMILARITY, NEIGHBOURS_PER_FACE, plan_clusters,
};
pub use photos::faces::component::{
    FaceModelDownloader, HttpFaceModelDownloader, download_and_install,
};
pub use photos::faces::service::{ClusterPage, DEFAULT_CROP_EDGE, FaceServiceError, MAX_CROP_EDGE};
pub use photos::faces::store::{MAX_NAME_CHARS, XMP_MATCH_IOU, match_xmp_regions};
pub use photos::faces::{
    ClusterId, ClusterSummary, DetectedFace, FACE_EDGE, FACE_STAGE, FaceBounds, FaceRecord,
    FaceStage, FacesGate, NewFace, PhotoFaceBackend, PhotoFaceService, SemanticFaceBackend,
};
pub use photos::job::{
    PhotoAnnotationService, PhotoConsent, PhotoFailure, PhotoFailuresPage, PhotoJobConfig,
    PhotoJobOptions, PhotoJobProgress, PhotoJobStatus, PolicyConsent, StageTiming,
    UnavailableStage, estimate_throughput,
};
pub use photos::labels::{LabelVocabulary, MAX_TAGS_PER_PHOTO, PhotoLabel, ScoredLabel};
pub use photos::model::{
    DescriptionOrigin, FieldSource, GeneratedFields, GenerationMethod, PhotoChangeKey, PhotoField,
    PhotoRecord, Sourced, TagOrigin, TagScore,
};
pub use photos::reduced::{
    ReducedImageError, ReducedImageLimits, clean_stale_temp_files, read_reduced_image_bounded,
};
pub use photos::reuse::{
    CaptionPriority, DEFAULT_NEAR_DUPLICATE_SIMILARITY, Neighbour, ReuseRules, caption_priority,
    choose_source,
};
pub use photos::scan::is_photo_name;
pub use photos::source::{
    ContentSignalSource, SourceEvidence, SourceStage, SourceVerdict, VectorContentSignals,
};
pub use photos::source_store::{SOURCE_STAGE, SourceFilter, SourcePage, SourcedPhoto};
pub use photos::stage::{
    AnnotationStage, EMBEDDED_XMP_HEADER_BYTES, ImportXmpStage, PhotoTarget, StageContext,
    StageError, StageOutput, UnavailableReason,
};
pub use photos::store::vector_id as photo_vector_id;
pub use photos::store::{
    Observation, PHOTO_INDEX_DIRECTORY, PhotoAnnotationStore, PhotoStoreError, XMP_IMPORT_STAGE,
};
pub use photos::tags::{
    CAPTION_REUSE_STAGE, CaptionReuseStage, FixedTagSettings, LiveTagSettings,
    PhotoTagSettingsSource, TAG_STAGE, TagStage, current_vocabulary,
};
pub use photos::vectors::{
    EMBEDDING_EDGE, IMAGE_EMBEDDING_STAGE, ImageEmbeddingStage, MAX_SEARCH_RESULTS,
    PhotoExclusionCleanup, PhotoSearchHit, PhotoVectorBackend, PhotoVectorError,
    PhotoVectorService, SemanticPhotoVectors, fuse_photo_hits,
};
pub use remote::discovery as network_discovery;
pub use remote::network_browser;
pub use semantic_host::semantic_component_mapping;
pub use semantic_host::semantic_indexing_policy::SemanticIndexingPolicy;
pub use semantic_host::semantic_library_mapping;
pub use settings::app_data;
pub use settings::diagnostics;

pub use error::{ApplicationError, RejectionExt};
pub use files::directory::DirectoryService;
pub use files::watched_folders::{CleanupMove, CleanupPreview};
pub use fm_ssh::{RemoteShellChannel, RemoteShellEvent, RemoteShellReader, RemoteShellWriter};
pub use service::FileManagerService;
pub use service_config::ServiceConfig;
pub use settings::action::{ActionRegistry, DuplicateActionId};
pub use settings::plugin_manager::PluginPanel;
