//! Thin HTTP adapter for case files (task 0484).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    ApplicationErrorDto, CaseDto, ExportCaseRequestDto, ExportedCaseDto, ListCasesRequestDto,
    ManifestCheckDto, UpdateCaseRequestDto, VerifyManifestRequestDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

#[utoipa::path(
    post,
    path = "/api/v1/semantic/cases/list",
    operation_id = "listCases",
    request_body = ListCasesRequestDto,
    responses(
        (status = 200, body = Vec<CaseDto>),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn list_cases(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ListCasesRequestDto>,
) -> Result<Json<Vec<CaseDto>>, ApiError> {
    state
        .service
        .list_cases(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/cases/update",
    operation_id = "updateCase",
    request_body = UpdateCaseRequestDto,
    responses(
        (status = 200, body = CaseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn update_case(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<UpdateCaseRequestDto>,
) -> Result<Json<CaseDto>, ApiError> {
    state
        .service
        .update_case(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/cases/export",
    operation_id = "exportCase",
    request_body = ExportCaseRequestDto,
    responses(
        (status = 200, body = ExportedCaseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn export_case(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ExportCaseRequestDto>,
) -> Result<Json<ExportedCaseDto>, ApiError> {
    state
        .service
        .export_case(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/cases/verify",
    operation_id = "verifyCaseManifest",
    request_body = VerifyManifestRequestDto,
    responses(
        (status = 200, body = ManifestCheckDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn verify_case_manifest(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VerifyManifestRequestDto>,
) -> Result<Json<ManifestCheckDto>, ApiError> {
    state
        .service
        .verify_case_manifest(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
