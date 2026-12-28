//! Thin handlers for the read-only document previews (task 0520).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    ApplicationErrorDto, CertificateFileDto, ExecutableInfoDto, FontInfoDto, MailPreviewDto,
    ReadCertificatesRequestDto, ReadExecutableRequestDto, ReadFontInfoRequestDto,
    ReadMailRequestDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// The names and coverage of a font file.
#[utoipa::path(
    post,
    path = "/api/v1/files/font",
    operation_id = "readFontInfo",
    request_body = ReadFontInfoRequestDto,
    responses(
        (status = 200, body = FontInfoDto),
        (status = 400, description = "Not a readable font", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_font_info(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadFontInfoRequestDto>,
) -> Result<Json<FontInfoDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_font_info(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// The public parts of a certificate file.
#[utoipa::path(
    post,
    path = "/api/v1/files/certificates",
    operation_id = "readCertificates",
    request_body = ReadCertificatesRequestDto,
    responses(
        (status = 200, body = CertificateFileDto),
        (status = 400, description = "Not a readable certificate", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_certificates(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadCertificatesRequestDto>,
) -> Result<Json<CertificateFileDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_certificates(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// The headers, body and attachment list of an e-mail file.
#[utoipa::path(
    post,
    path = "/api/v1/files/mail",
    operation_id = "readMail",
    request_body = ReadMailRequestDto,
    responses(
        (status = 200, body = MailPreviewDto),
        (status = 400, description = "Not a readable message", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_mail(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadMailRequestDto>,
) -> Result<Json<MailPreviewDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_mail(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// What an executable, `.app` folder or `.apk` is.
#[utoipa::path(
    post,
    path = "/api/v1/files/executable",
    operation_id = "readExecutable",
    request_body = ReadExecutableRequestDto,
    responses(
        (status = 200, body = ExecutableInfoDto),
        (status = 400, description = "Not a readable executable", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_executable(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadExecutableRequestDto>,
) -> Result<Json<ExecutableInfoDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_executable(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
