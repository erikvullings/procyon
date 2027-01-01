//! Thin byte-range read and content-search REST handlers for the in-app
//! large file viewer (task 0088).

use axum::extract::{Extension, Path, State};
use axum::{Json, http::StatusCode};
use fm_transport_dto::{
    ApplicationErrorDto, ArchiveCredentialRequestDto, ArchiveEditDto, ArchiveSummaryRequestDto,
    ArchiveSummaryResponseDto, AssignFileTagRequestDto, AudioTagsDto,
    CalculateFolderSizeRequestDto, CalculateFolderSizeResponseDto, CompareDiskUsageScanRequestDto,
    CompareDiskUsageScanResponseDto, ConvertGeoTextRequestDto, ConvertGeoTextResponseDto,
    CreateFaviconRequestDto, CreateFaviconResponseDto, CreateFileTagRequestDto,
    CreateFileWithContentRequestDto, CreateShareLinkRequestDto, DeleteFileTagRequestDto,
    DeleteSavedDiskUsageScanRequestDto, DocxPreviewSessionRequestDto, EntrySummaryDto,
    ExtractAudioCoverRequestDto, FileTagDto, GeoDocumentDto, GetFileGitHistoryRequestDto,
    GetFileGitHistoryResponseDto, GetFileTagsRequestDto, GetFileTagsResponseDto,
    GetGitRepositoryRequestDto, GetGitRepositoryResponseDto, ImageMetadataDto,
    ListFileTagsResponseDto, ListSavedDiskUsageScansRequestDto, ListSavedDiskUsageScansResponseDto,
    LoadEditableFileRequestDto, LoadEditableFileResponseDto, LocationDto,
    OpenDocxPreviewRequestDto, OpenDocxPreviewResponseDto, OpenPptxPreviewRequestDto,
    OpenPptxPreviewResponseDto, OpenSqliteViewRequestDto, OpenSqliteViewResponseDto,
    OpenStructuredViewRequestDto, OpenStructuredViewResponseDto, ParseGeoTextRequestDto,
    PptxPreviewSessionRequestDto, PreviewGeoConversionRequestDto, PreviewGeoConversionResponseDto,
    PreviewGeoMinifyRequestDto, PreviewGeoMinifyResponseDto, PreviousVersionTargetDto,
    PreviousVersionsRequestDto, PreviousVersionsResponseDto, QuerySqliteViewRequestDto,
    QuerySqliteViewResponseDto, ReadAudioTagsRequestDto, ReadDocxPreviewResourceRequestDto,
    ReadDocxPreviewResourceResponseDto, ReadFileRangeRequestDto, ReadFileRangeResponseDto,
    ReadGeoFileRequestDto, ReadImageGpsRequestDto, ReadImageGpsResponseDto,
    ReadImageMetadataRequestDto, ReadImageSummariesRequestDto, ReadImageSummariesResponseDto,
    ReadPhotoCullingRequestDto, ReadPhotoCullingResponseDto, ReadPptxPreviewPdfRequestDto,
    ReadStructuredJsonWindowRequestDto, ReadStructuredJsonWindowResponseDto,
    ReadStructuredRowsRequestDto, ReadStructuredRowsResponseDto, RememberedArchivePasswordDto,
    RememberedArchivePasswordRequestDto, ResolveArchiveEditRequestDto,
    ResolveMetadataTokensRequestDto, ResolveMetadataTokensResponseDto, SaveDiskUsageScanRequestDto,
    SaveEditableFileRequestDto, SaveEditableFileResponseDto, SavedDiskUsageScanDto,
    SavedVersionCopyDto, ScanDiskUsageRequestDto, SearchInFileRequestDto, SearchInFileResponseDto,
    SearchStructuredRowsRequestDto, SearchStructuredRowsResponseDto, ShareLinkDto,
    SqliteViewSessionRequestDto, StructuredViewSessionRequestDto, StructuredViewStatusDto,
    SwitchGitBranchRequestDto, SwitchGitBranchResponseDto, UpdateFileTagRequestDto,
    UpdateStructuredViewRequestDto, ValidateRenameBatchRequestDto, ValidateRenameBatchResponseDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Caches an archive password for this backend session only.
#[utoipa::path(
    post,
    path = "/api/v1/archives/credential",
    operation_id = "cacheArchivePassword",
    request_body = ArchiveCredentialRequestDto,
    responses(
        (status = 204, description = "Credential cached for this backend session"),
        (status = 400, description = "The archive location was invalid", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn cache_archive_password(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ArchiveCredentialRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .cache_archive_password(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Uses the archive password the person asked Procyon to remember, if there is one.
#[utoipa::path(
    post,
    path = "/api/v1/archives/credential/remembered",
    operation_id = "useRememberedArchivePassword",
    request_body = RememberedArchivePasswordRequestDto,
    responses(
        (status = 200, description = "Whether a remembered password was applied", body = RememberedArchivePasswordDto),
        (status = 400, description = "The archive location was invalid", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn use_remembered_archive_password(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RememberedArchivePasswordRequestDto>,
) -> Result<Json<RememberedArchivePasswordDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .use_remembered_archive_password(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Lists nested archives whose changes are not yet written back to their containing archive.
#[utoipa::path(
    get,
    path = "/api/v1/archives/edits",
    operation_id = "listArchiveEdits",
    responses((status = 200, description = "Nested archives with pending changes", body = Vec<ArchiveEditDto>))
)]
pub(crate) async fn list_archive_edits(State(state): State<AppState>) -> Json<Vec<ArchiveEditDto>> {
    Json(state.service.archive_edits())
}

/// Writes a nested archive's pending changes into its containing archive, or discards them.
#[utoipa::path(
    post,
    path = "/api/v1/archives/edits/resolve",
    operation_id = "resolveArchiveEdit",
    request_body = ResolveArchiveEditRequestDto,
    responses(
        (status = 204, description = "The pending changes were written back or discarded"),
        (status = 400, description = "The archive location was invalid or the write-back failed", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn resolve_archive_edit(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ResolveArchiveEditRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .resolve_archive_edit(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Draws a website icon set from a picture into a `favicon` folder.
#[utoipa::path(
    post,
    path = "/api/v1/files/favicon",
    operation_id = "createFavicon",
    request_body = CreateFaviconRequestDto,
    responses(
        (status = 200, body = CreateFaviconResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 409, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn create_favicon(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateFaviconRequestDto>,
) -> Result<Json<CreateFaviconResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in [&request.source, &request.folder] {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .create_favicon(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Creates a file with the given content; refuses to replace one.
#[utoipa::path(
    post,
    path = "/api/v1/files/create",
    operation_id = "createFileWithContent",
    request_body = CreateFileWithContentRequestDto,
    responses(
        (status = 204, description = "The file was created"),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 409, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn create_file_with_content(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateFileWithContentRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .create_file_with_content(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads one bounded byte range from a single file.
#[utoipa::path(
    post,
    path = "/api/v1/files/range",
    operation_id = "readFileRange",
    request_body = ReadFileRangeRequestDto,
    responses(
        (status = 200, description = "The requested byte range", body = ReadFileRangeResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The file is unreadable", body = ApplicationErrorDto),
        (status = 404, description = "The file does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_file_range(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadFileRangeRequestDto>,
) -> Result<Json<ReadFileRangeResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_file_range(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Resolves audio-tag and EXIF tokens for multi-rename patterns (task 0267).
#[utoipa::path(
    post,
    path = "/api/v1/files/metadata-tokens",
    operation_id = "resolveMetadataTokens",
    request_body = ResolveMetadataTokensRequestDto,
    responses(
        (status = 200, description = "Resolved token values per file", body = ResolveMetadataTokensResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "A file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn resolve_metadata_tokens(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ResolveMetadataTokensRequestDto>,
) -> Result<Json<ResolveMetadataTokensResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .resolve_metadata_tokens(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads all EXIF, GPS, IPTC, XMP and ICC tags of an image (task 0273).
#[utoipa::path(
    post,
    path = "/api/v1/files/image-metadata",
    operation_id = "readImageMetadata",
    request_body = ReadImageMetadataRequestDto,
    responses(
        (status = 200, description = "Image metadata grouped by namespace", body = ImageMetadataDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The file does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_image_metadata(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadImageMetadataRequestDto>,
) -> Result<Json<ImageMetadataDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_image_metadata(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads GPS positions and capture times of many images (task 0276).
#[utoipa::path(
    post,
    path = "/api/v1/files/image-gps",
    operation_id = "readImageGps",
    request_body = ReadImageGpsRequestDto,
    responses(
        (status = 200, description = "GPS data per image", body = ReadImageGpsResponseDto),
        (status = 400, description = "Too many images", body = ApplicationErrorDto),
        (status = 403, description = "An image is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_image_gps(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadImageGpsRequestDto>,
) -> Result<Json<ReadImageGpsResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .read_image_gps(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads a short display summary of many images for grid captions and tooltips (task 0347).
#[utoipa::path(
    post,
    path = "/api/v1/files/image-summaries",
    operation_id = "readImageSummaries",
    request_body = ReadImageSummariesRequestDto,
    responses(
        (status = 200, description = "Display summary per image", body = ReadImageSummariesResponseDto),
        (status = 400, description = "Too many images", body = ApplicationErrorDto),
        (status = 403, description = "An image is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_image_summaries(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadImageSummariesRequestDto>,
) -> Result<Json<ReadImageSummariesResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .read_image_summaries(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// The rating, pick flag and colour label of photos (task 0518).
#[utoipa::path(
    post,
    path = "/api/v1/photos/culling/read",
    operation_id = "readPhotoCulling",
    request_body = ReadPhotoCullingRequestDto,
    responses(
        (status = 200, description = "Culling values per photo", body = ReadPhotoCullingResponseDto),
        (status = 400, description = "Too many photos", body = ApplicationErrorDto),
        (status = 403, description = "A photo is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_photo_culling(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadPhotoCullingRequestDto>,
) -> Result<Json<ReadPhotoCullingResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .read_photo_culling(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads a GeoJSON, GPX, KML or KMZ file into GeoJSON features for the map viewer (task 0277).
#[utoipa::path(
    post,
    path = "/api/v1/files/geo/read",
    operation_id = "readGeoFile",
    request_body = ReadGeoFileRequestDto,
    responses(
        (status = 200, description = "The features, or the reason the file could not be read", body = GeoDocumentDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The file does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_geo_file(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadGeoFileRequestDto>,
) -> Result<Json<GeoDocumentDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_geo_file(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// The editable tags of audio files (task 0538).
#[utoipa::path(
    post,
    path = "/api/v1/audio/tags",
    operation_id = "readAudioTags",
    request_body = ReadAudioTagsRequestDto,
    responses(
        (status = 200, description = "One entry per file", body = Vec<AudioTagsDto>),
        (status = 403, description = "A file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_audio_tags(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadAudioTagsRequestDto>,
) -> Result<Json<Vec<AudioTagsDto>>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .read_audio_tags(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Saves an audio file's embedded cover beside it (task 0538).
#[utoipa::path(
    post,
    path = "/api/v1/audio/cover",
    operation_id = "extractAudioCover",
    request_body = ExtractAudioCoverRequestDto,
    responses(
        (status = 200, description = "The new picture file", body = LocationDto),
        (status = 403, description = "A file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn extract_audio_cover(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ExtractAudioCoverRequestDto>,
) -> Result<Json<LocationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .extract_audio_cover(request.location)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reports what converting geographic files to another format would lose (task 0281).
#[utoipa::path(
    post,
    path = "/api/v1/geo/convert/preview",
    operation_id = "previewGeoConversion",
    request_body = PreviewGeoConversionRequestDto,
    responses(
        (status = 200, description = "A report per file", body = PreviewGeoConversionResponseDto),
        (status = 400, description = "Unknown format or too many files", body = ApplicationErrorDto),
        (status = 403, description = "A file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn preview_geo_conversion(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PreviewGeoConversionRequestDto>,
) -> Result<Json<PreviewGeoConversionResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .preview_geo_conversion(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reports sizes and statistics of a minification without writing anything (task 0282).
#[utoipa::path(
    post,
    path = "/api/v1/geo/minify/preview",
    operation_id = "previewGeoMinify",
    request_body = PreviewGeoMinifyRequestDto,
    responses(
        (status = 200, description = "Sizes, statistics and the minified features", body = PreviewGeoMinifyResponseDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn preview_geo_minify(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PreviewGeoMinifyRequestDto>,
) -> Result<Json<PreviewGeoMinifyResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .preview_geo_minify(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Converts GeoJSON text into another text format for editor export (task 0281).
#[utoipa::path(
    post,
    path = "/api/v1/geo/convert/text",
    operation_id = "convertGeoText",
    request_body = ConvertGeoTextRequestDto,
    responses(
        (status = 200, description = "The converted text", body = ConvertGeoTextResponseDto),
        (status = 400, description = "Invalid GeoJSON or unsupported format", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn convert_geo_text(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ConvertGeoTextRequestDto>,
) -> Result<Json<ConvertGeoTextResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .convert_geo_text(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Parses GeoJSON text for live validation in editors (task 0278).
#[utoipa::path(
    post,
    path = "/api/v1/geo/parse",
    operation_id = "parseGeoText",
    request_body = ParseGeoTextRequestDto,
    responses((status = 200, description = "The features, or why the text is invalid", body = GeoDocumentDto))
)]
pub(crate) async fn parse_geo_text(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ParseGeoTextRequestDto>,
) -> Result<Json<GeoDocumentDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .parse_geo_text(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Opens a bounded semantic DOCX preview session.
#[utoipa::path(post, path = "/api/v1/files/docx/open", operation_id = "openDocxPreview",
    request_body = OpenDocxPreviewRequestDto,
    responses((status = 200, body = OpenDocxPreviewResponseDto), (status = 400, body = ApplicationErrorDto), (status = 403, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn open_docx_preview(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<OpenDocxPreviewRequestDto>,
) -> Result<Json<OpenDocxPreviewResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .open_docx_preview(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads one bounded embedded image from a DOCX preview session.
#[utoipa::path(post, path = "/api/v1/files/docx/resource", operation_id = "readDocxPreviewResource",
    request_body = ReadDocxPreviewResourceRequestDto,
    responses((status = 200, body = ReadDocxPreviewResourceResponseDto), (status = 404, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn read_docx_preview_resource(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadDocxPreviewResourceRequestDto>,
) -> Result<Json<ReadDocxPreviewResourceResponseDto>, ApiError> {
    state
        .service
        .read_docx_preview_resource(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Cancels and releases a DOCX preview session.
#[utoipa::path(post, path = "/api/v1/files/docx/close", operation_id = "closeDocxPreview",
    request_body = DocxPreviewSessionRequestDto,
    responses((status = 204), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn close_docx_preview(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DocxPreviewSessionRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .service
        .close_docx_preview(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Opens a bounded rendered PowerPoint preview session.
#[utoipa::path(post, path = "/api/v1/files/pptx/open", operation_id = "openPptxPreview",
    request_body = OpenPptxPreviewRequestDto,
    responses((status = 200, body = OpenPptxPreviewResponseDto), (status = 400, body = ApplicationErrorDto), (status = 403, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn open_pptx_preview(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<OpenPptxPreviewRequestDto>,
) -> Result<Json<OpenPptxPreviewResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .open_pptx_preview(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads one bounded byte range from a rendered PowerPoint PDF.
#[utoipa::path(post, path = "/api/v1/files/pptx/pdf", operation_id = "readPptxPreviewPdf",
    request_body = ReadPptxPreviewPdfRequestDto,
    responses((status = 200, body = ReadFileRangeResponseDto), (status = 400, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn read_pptx_preview_pdf(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadPptxPreviewPdfRequestDto>,
) -> Result<Json<ReadFileRangeResponseDto>, ApiError> {
    state
        .service
        .read_pptx_preview_pdf(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Cancels and releases a PPTX preview session.
#[utoipa::path(post, path = "/api/v1/files/pptx/close", operation_id = "closePptxPreview",
    request_body = PptxPreviewSessionRequestDto,
    responses((status = 204), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn close_pptx_preview(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PptxPreviewSessionRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .service
        .close_pptx_preview(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Opens a provider-neutral structured-data viewer session.
#[utoipa::path(post, path = "/api/v1/files/structured/open", operation_id = "openStructuredView",
    request_body = OpenStructuredViewRequestDto,
    responses((status = 200, body = OpenStructuredViewResponseDto), (status = 400, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn open_structured_view(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<OpenStructuredViewRequestDto>,
) -> Result<Json<OpenStructuredViewResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .open_structured_view(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/structured/status", operation_id = "getStructuredViewStatus",
    request_body = StructuredViewSessionRequestDto,
    responses((status = 200, body = StructuredViewStatusDto), (status = 404, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn structured_view_status(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<StructuredViewSessionRequestDto>,
) -> Result<Json<StructuredViewStatusDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .structured_view_status(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/structured/update", operation_id = "updateStructuredView",
    request_body = UpdateStructuredViewRequestDto,
    responses((status = 200, body = OpenStructuredViewResponseDto), (status = 400, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn update_structured_view(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<UpdateStructuredViewRequestDto>,
) -> Result<Json<OpenStructuredViewResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .update_structured_view(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/structured/rows", operation_id = "readStructuredRows",
    request_body = ReadStructuredRowsRequestDto,
    responses((status = 200, body = ReadStructuredRowsResponseDto), (status = 400, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn read_structured_rows(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadStructuredRowsRequestDto>,
) -> Result<Json<ReadStructuredRowsResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .read_structured_rows(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/structured/json-window", operation_id = "readStructuredJsonWindow",
    request_body = ReadStructuredJsonWindowRequestDto,
    responses((status = 200, body = ReadStructuredJsonWindowResponseDto), (status = 400, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn read_structured_json_window(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadStructuredJsonWindowRequestDto>,
) -> Result<Json<ReadStructuredJsonWindowResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .read_structured_json_window(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/structured/search", operation_id = "searchStructuredRows",
    request_body = SearchStructuredRowsRequestDto,
    responses((status = 200, body = SearchStructuredRowsResponseDto), (status = 400, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn search_structured_rows(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SearchStructuredRowsRequestDto>,
) -> Result<Json<SearchStructuredRowsResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .search_structured_rows(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/structured/close", operation_id = "closeStructuredView",
    request_body = StructuredViewSessionRequestDto,
    responses((status = 204), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn close_structured_view(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<StructuredViewSessionRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .close_structured_view(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Opens a read-only SQLite database viewer session.
#[utoipa::path(post, path = "/api/v1/files/sqlite/open", operation_id = "openSqliteView",
    request_body = OpenSqliteViewRequestDto,
    responses((status = 200, body = OpenSqliteViewResponseDto), (status = 400, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn open_sqlite_view(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<OpenSqliteViewRequestDto>,
) -> Result<Json<OpenSqliteViewResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .open_sqlite_view(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Reads one bounded page of a SQLite table, view or read-only SQL result.
#[utoipa::path(post, path = "/api/v1/files/sqlite/query", operation_id = "querySqliteView",
    request_body = QuerySqliteViewRequestDto,
    responses((status = 200, body = QuerySqliteViewResponseDto), (status = 400, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn query_sqlite_view(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<QuerySqliteViewRequestDto>,
) -> Result<Json<QuerySqliteViewResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .query_sqlite_view(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Closes a SQLite viewer session.
#[utoipa::path(post, path = "/api/v1/files/sqlite/close", operation_id = "closeSqliteView",
    request_body = SqliteViewSessionRequestDto,
    responses((status = 204), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn close_sqlite_view(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SqliteViewSessionRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .close_sqlite_view(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/editable/load", operation_id = "loadEditableFile",
    request_body = LoadEditableFileRequestDto,
    responses((status = 200, body = LoadEditableFileResponseDto), (status = 400, body = ApplicationErrorDto), (status = 404, body = ApplicationErrorDto)))]
pub(crate) async fn load_editable_file(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<LoadEditableFileRequestDto>,
) -> Result<Json<LoadEditableFileResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .load_editable_file(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(post, path = "/api/v1/files/editable/save", operation_id = "saveEditableFile",
    request_body = SaveEditableFileRequestDto,
    responses((status = 200, body = SaveEditableFileResponseDto), (status = 400, body = ApplicationErrorDto), (status = 409, body = ApplicationErrorDto)))]
pub(crate) async fn save_editable_file(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    session_id: crate::audit::SessionIdHeader,
    Json(request): Json<SaveEditableFileRequestDto>,
) -> Result<Json<SaveEditableFileResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    if let Some(destination) = &request.destination {
        crate::error::require_within_roots(destination, &state.accessible_roots, request_id)?;
    }
    let audit_target = request
        .destination
        .as_ref()
        .unwrap_or(&request.location)
        .uri
        .clone();
    let result = state
        .service
        .save_editable_file(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id));
    if result.is_ok() {
        crate::audit::AuditEvent::new(
            crate::audit::AuditOperation::Overwrite,
            audit_target,
            session_id.0,
        )
        .log();
    }
    result
}

/// Searches a single file's content for a substring or regex.
#[utoipa::path(
    post,
    path = "/api/v1/files/search",
    operation_id = "searchInFile",
    request_body = SearchInFileRequestDto,
    responses(
        (status = 200, description = "Matches found in the file", body = SearchInFileResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The file is unreadable", body = ApplicationErrorDto),
        (status = 404, description = "The file does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn search_in_file(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SearchInFileRequestDto>,
) -> Result<Json<SearchInFileResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .search_in_file(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Recursively sums a directory's total size (task 0071's Total Commander-style folder-size key).
#[utoipa::path(
    post,
    path = "/api/v1/directories/size",
    operation_id = "calculateFolderSize",
    request_body = CalculateFolderSizeRequestDto,
    responses(
        (status = 200, description = "The directory's recursive total size", body = CalculateFolderSizeResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The directory is unreadable", body = ApplicationErrorDto),
        (status = 404, description = "The directory does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn calculate_folder_size(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CalculateFolderSizeRequestDto>,
) -> Result<Json<CalculateFolderSizeResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .calculate_folder_size(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Computes the F3 archive summary through the archive provider's virtual root.
#[utoipa::path(
    post,
    path = "/api/v1/archives/summary",
    operation_id = "archiveSummary",
    request_body = ArchiveSummaryRequestDto,
    responses(
        (status = 200, description = "The archive summary", body = ArchiveSummaryResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The archive is unreadable", body = ApplicationErrorDto),
        (status = 404, description = "The archive does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn archive_summary(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ArchiveSummaryRequestDto>,
) -> Result<Json<ArchiveSummaryResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .archive_summary(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Checks a batch rename before it runs (task 0524).
#[utoipa::path(
    post,
    path = "/api/v1/files/rename/validate",
    operation_id = "validateRenameBatch",
    request_body = ValidateRenameBatchRequestDto,
    responses(
        (status = 200, description = "The problems found, empty when the batch can run", body = ValidateRenameBatchResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "A location is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn validate_rename_batch(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ValidateRenameBatchRequestDto>,
) -> Result<Json<ValidateRenameBatchResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for item in &request.items {
        crate::error::require_within_roots(&item.location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .validate_rename_batch(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Keeps a finished disk-usage scan (task 0516).
#[utoipa::path(
    post,
    path = "/api/v1/disk-usage/scans",
    operation_id = "saveDiskUsageScan",
    request_body = SaveDiskUsageScanRequestDto,
    responses(
        (status = 200, description = "Done", body = SavedDiskUsageScanDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 404, description = "No such scan", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn save_disk_usage_scan(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SaveDiskUsageScanRequestDto>,
) -> Result<Json<SavedDiskUsageScanDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .save_disk_usage_scan(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Lists the scans saved for a folder (task 0516).
#[utoipa::path(
    post,
    path = "/api/v1/disk-usage/scans/list",
    operation_id = "listSavedDiskUsageScans",
    request_body = ListSavedDiskUsageScansRequestDto,
    responses(
        (status = 200, description = "Done", body = ListSavedDiskUsageScansResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 404, description = "No such scan", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn list_saved_disk_usage_scans(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ListSavedDiskUsageScansRequestDto>,
) -> Result<Json<ListSavedDiskUsageScansResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .list_saved_disk_usage_scans(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Removes a saved disk-usage scan (task 0516).
#[utoipa::path(
    post,
    path = "/api/v1/disk-usage/scans/delete",
    operation_id = "deleteSavedDiskUsageScan",
    request_body = DeleteSavedDiskUsageScanRequestDto,
    responses(
        (status = 204, description = "Done"),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 404, description = "No such scan", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn delete_saved_disk_usage_scan(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DeleteSavedDiskUsageScanRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .delete_saved_disk_usage_scan(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Compares a finished scan with a saved one (task 0516).
#[utoipa::path(
    post,
    path = "/api/v1/disk-usage/scans/compare",
    operation_id = "compareDiskUsageScan",
    request_body = CompareDiskUsageScanRequestDto,
    responses(
        (status = 200, description = "Done", body = CompareDiskUsageScanResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 404, description = "No such scan", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn compare_disk_usage_scan(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CompareDiskUsageScanRequestDto>,
) -> Result<Json<CompareDiskUsageScanResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .compare_disk_usage_scan(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Lists the earlier copies of a file or folder kept in storage snapshots (task 0534).
#[utoipa::path(
    post,
    path = "/api/v1/files/previous-versions",
    operation_id = "previousVersions",
    request_body = PreviousVersionsRequestDto,
    responses(
        (status = 200, description = "The earlier copies, newest first", body = PreviousVersionsResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The location is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn previous_versions(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PreviousVersionsRequestDto>,
) -> Result<Json<PreviousVersionsResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .previous_versions(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Creates a share link for a file or folder on a storage service (task 0507).
#[utoipa::path(
    post,
    path = "/api/v1/files/share-link",
    operation_id = "createShareLink",
    request_body = CreateShareLinkRequestDto,
    responses(
        (status = 200, description = "The link", body = ShareLinkDto),
        (status = 400, description = "The location has no share links, or the request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The service refuses this kind of link, or the location is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The item does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn create_share_link(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateShareLinkRequestDto>,
) -> Result<Json<ShareLinkDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .create_share_link(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Puts an earlier version of a file or folder back (tasks 0507, 0534).
#[utoipa::path(
    post,
    path = "/api/v1/files/previous-versions/restore",
    operation_id = "restorePreviousVersion",
    request_body = PreviousVersionTargetDto,
    responses(
        (status = 204, description = "The version is restored, or being copied back by an operation"),
        (status = 400, description = "The version is not available, or the request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The location is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The file or version does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn restore_previous_version(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PreviousVersionTargetDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .restore_previous_version(request)
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Downloads a service's version of a file so it can be viewed or compared (task 0534).
#[utoipa::path(
    post,
    path = "/api/v1/files/previous-versions/open",
    operation_id = "openPreviousVersion",
    request_body = PreviousVersionTargetDto,
    responses(
        (status = 200, description = "A read-only local copy of the version", body = EntrySummaryDto),
        (status = 400, description = "The version is not available, or the request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The location is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The file or version does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn open_previous_version(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PreviousVersionTargetDto>,
) -> Result<Json<EntrySummaryDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .open_previous_version(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Saves an earlier version of a file as a new file beside it (tasks 0507, 0534).
#[utoipa::path(
    post,
    path = "/api/v1/files/previous-versions/save-copy",
    operation_id = "savePreviousVersionCopy",
    request_body = PreviousVersionTargetDto,
    responses(
        (status = 200, description = "The new file", body = SavedVersionCopyDto),
        (status = 400, description = "The version is not available, or the request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The location is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The file or version does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn save_previous_version_copy(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PreviousVersionTargetDto>,
) -> Result<Json<SavedVersionCopyDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .save_previous_version_copy(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Starts a hierarchical logical/physical disk-usage scan for one local directory.
#[utoipa::path(
    post,
    path = "/api/v1/directories/disk-usage",
    operation_id = "scanDiskUsage",
    request_body = ScanDiskUsageRequestDto,
    responses(
        (status = 202, description = "The event-driven disk-usage scan was accepted"),
        (status = 400, description = "The location is not a local directory", body = ApplicationErrorDto),
        (status = 403, description = "The directory is unreadable", body = ApplicationErrorDto),
        (status = 404, description = "The directory does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn scan_disk_usage(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ScanDiskUsageRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    let service = state.service.clone();
    let task = tokio::spawn(async move {
        service.run_disk_usage_job(request).await;
    });
    std::mem::drop(task);
    Ok(StatusCode::ACCEPTED)
}

/// Cancels a running disk-usage scan (task 0118 follow-up), for aborting/closing a scan's tab so
/// the blocking traversal actually stops instead of continuing unobserved.
#[utoipa::path(
    delete,
    path = "/api/v1/directories/disk-usage/{scanId}",
    operation_id = "cancelDiskUsage",
    params(("scanId" = Uuid, Path)),
    responses(
        (status = 204, description = "The scan was cancelled"),
        (status = 404, description = "No scan is running with that id", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn cancel_disk_usage(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(scan_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    state
        .service
        .cancel_disk_usage(scan_id)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Fetches a file's git commit history, for the Alt+Space metadata panel's history section
/// (task 0135). Local provider only; returns an empty commit list (never an error) when the
/// file is outside a git working tree, on a non-local provider, or not yet committed.
#[utoipa::path(
    post,
    path = "/api/v1/files/git-history",
    operation_id = "getFileGitHistory",
    request_body = GetFileGitHistoryRequestDto,
    responses(
        (status = 200, description = "Commits touching the file, newest first", body = GetFileGitHistoryResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_file_git_history(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GetFileGitHistoryRequestDto>,
) -> Result<Json<GetFileGitHistoryResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    crate::error::require_repository_within_roots(&state, &request.location, request_id)?;
    Ok(Json(state.service.git_file_history(request).await))
}

/// The git state of the working tree that owns a folder: current branch, local branches and
/// how far the branch is from its upstream (task 0331). Local provider only; `repository` is
/// absent (never an error) outside a git working tree.
#[utoipa::path(
    post,
    path = "/api/v1/files/git-repository",
    operation_id = "getGitRepository",
    request_body = GetGitRepositoryRequestDto,
    responses(
        (status = 200, description = "The working tree's git state, if any", body = GetGitRepositoryResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_git_repository(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GetGitRepositoryRequestDto>,
) -> Result<Json<GetGitRepositoryResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    crate::error::require_repository_within_roots(&state, &request.location, request_id)?;
    Ok(Json(state.service.git_repository(request).await))
}

/// Switches a working tree to a local branch. Local changes that the switch would overwrite
/// refuse it: the response then has `switched` false and lists the conflicting paths (task 0331).
#[utoipa::path(
    post,
    path = "/api/v1/files/git-switch-branch",
    operation_id = "switchGitBranch",
    request_body = SwitchGitBranchRequestDto,
    responses(
        (status = 200, description = "Whether the branch is now checked out", body = SwitchGitBranchResponseDto),
        (status = 400, description = "Unknown branch or not a git working tree", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn switch_git_branch(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SwitchGitBranchRequestDto>,
) -> Result<Json<SwitchGitBranchResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    crate::error::require_repository_within_roots(&state, &request.location, request_id)?;
    state
        .service
        .switch_git_branch(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// The tags the given entries carry (task 0330). Untagged entries are omitted.
#[utoipa::path(
    post,
    path = "/api/v1/tags/entries",
    operation_id = "getFileTags",
    request_body = GetFileTagsRequestDto,
    responses(
        (status = 200, description = "The tagged entries among those asked for", body = GetFileTagsResponseDto),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_file_tags(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GetFileTagsRequestDto>,
) -> Result<Json<GetFileTagsResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .file_tags(request)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Adds or removes one tag on entries (task 0330).
#[utoipa::path(
    post,
    path = "/api/v1/tags/assign",
    operation_id = "assignFileTag",
    request_body = AssignFileTagRequestDto,
    responses(
        (status = 204, description = "The tag was updated"),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 404, description = "No such tag", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn assign_file_tag(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<AssignFileTagRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in &request.locations {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .assign_file_tag(request)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Every tag with its entry count, in creation order (task 0330).
#[utoipa::path(
    get,
    path = "/api/v1/tags",
    operation_id = "listFileTags",
    responses(
        (status = 200, description = "One row per tag", body = ListFileTagsResponseDto),
    )
)]
pub(crate) async fn list_file_tags(State(state): State<AppState>) -> Json<ListFileTagsResponseDto> {
    Json(state.service.list_file_tags())
}

/// Creates a tag (task 0330).
#[utoipa::path(
    post,
    path = "/api/v1/tags",
    operation_id = "createFileTag",
    request_body = CreateFileTagRequestDto,
    responses(
        (status = 200, description = "The new tag", body = FileTagDto),
        (status = 400, description = "A blank or duplicate name, or too many tags", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn create_file_tag(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateFileTagRequestDto>,
) -> Result<Json<FileTagDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .create_file_tag(request)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Renames and/or recolours a tag (task 0330).
#[utoipa::path(
    post,
    path = "/api/v1/tags/update",
    operation_id = "updateFileTag",
    request_body = UpdateFileTagRequestDto,
    responses(
        (status = 204, description = "The tag was updated"),
        (status = 400, description = "A blank or duplicate name", body = ApplicationErrorDto),
        (status = 404, description = "No such tag", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn update_file_tag(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<UpdateFileTagRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .update_file_tag(request)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Deletes a tag and takes it off every entry (task 0330).
#[utoipa::path(
    post,
    path = "/api/v1/tags/delete",
    operation_id = "deleteFileTag",
    request_body = DeleteFileTagRequestDto,
    responses(
        (status = 204, description = "The tag was deleted"),
        (status = 404, description = "No such tag", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn delete_file_tag(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DeleteFileTagRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .delete_file_tag(&request.id)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}
