use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    ApplicationErrorDto, ProposeThemeConceptRequestDto, ProposedConceptDto, ThemeGapsDto,
    ThemeGapsRequestDto,
};

use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/gaps",
    operation_id = "getThemeGaps",
    request_body = ThemeGapsRequestDto,
    responses(
        (status = 200, body = ThemeGapsDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn gaps(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ThemeGapsRequestDto>,
) -> Result<Json<ThemeGapsDto>, ApiError> {
    state
        .service
        .get_theme_gaps(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/propose-concept",
    operation_id = "proposeThemeConcept",
    request_body = ProposeThemeConceptRequestDto,
    responses(
        (status = 200, body = ProposedConceptDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn propose(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ProposeThemeConceptRequestDto>,
) -> Result<Json<ProposedConceptDto>, ApiError> {
    state
        .service
        .propose_theme_concept(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
