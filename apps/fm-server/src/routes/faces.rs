//! Thin REST adapter for face recognition: the optional component, clusters and people (task 0427).

use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use fm_transport_dto::{
    ApplicationErrorDto, EnableFacesRequestDto, FaceClusterPageDto, FaceDetailDto,
    FacesComponentStatusDto, ListFaceClustersRequestDto, MergeFaceClustersRequestDto,
    NameFaceClusterRequestDto, PhotoSearchRequestDto, PhotoSearchResponseDto,
    RejectFacesRequestDto, RejectFacesResponseDto, RemoveFacesResponseDto,
    SplitFaceClusterRequestDto, SplitFaceClusterResponseDto,
};
use serde::Deserialize;
use tower_http::request_id::RequestId;

use crate::{
    error::{ApiError, extract_request_id},
    state::AppState,
};

/// Optional edge of a face crop.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FaceCropQuery {
    /// Longest edge in pixels, clamped to a safe range.
    edge: Option<u32>,
}

#[utoipa::path(
    get,
    path = "/api/v1/faces/component",
    operation_id = "getFacesComponent",
    responses(
        (status = 200, body = FacesComponentStatusDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_faces_component(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<FacesComponentStatusDto>, ApiError> {
    state
        .service
        .faces_status()
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/faces/component",
    operation_id = "removeFacesComponent",
    responses(
        (status = 200, body = RemoveFacesResponseDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn remove_faces_component(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<RemoveFacesResponseDto>, ApiError> {
    state
        .service
        .remove_faces()
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/component/enable",
    operation_id = "enableFaces",
    request_body = EnableFacesRequestDto,
    responses(
        (status = 200, body = FacesComponentStatusDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn enable_faces_component(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EnableFacesRequestDto>,
) -> Result<Json<FacesComponentStatusDto>, ApiError> {
    state
        .service
        .enable_faces(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/component/install",
    operation_id = "installFaces",
    responses(
        (status = 200, body = FacesComponentStatusDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn install_faces_component(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<FacesComponentStatusDto>, ApiError> {
    state
        .service
        .install_faces()
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/clusters/list",
    operation_id = "listFaceClusters",
    request_body = ListFaceClustersRequestDto,
    responses(
        (status = 200, body = FaceClusterPageDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn list_face_clusters(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ListFaceClustersRequestDto>,
) -> Result<Json<FaceClusterPageDto>, ApiError> {
    state
        .service
        .face_clusters(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/clusters/name",
    operation_id = "nameFaceCluster",
    request_body = NameFaceClusterRequestDto,
    responses(
        (status = 204),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn name_face_cluster(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<NameFaceClusterRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .service
        .name_face_cluster(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/clusters/merge",
    operation_id = "mergeFaceClusters",
    request_body = MergeFaceClustersRequestDto,
    responses(
        (status = 204),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn merge_face_clusters(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<MergeFaceClustersRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .service
        .merge_face_clusters(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/clusters/split",
    operation_id = "splitFaceCluster",
    request_body = SplitFaceClusterRequestDto,
    responses(
        (status = 200, body = SplitFaceClusterResponseDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn split_face_cluster(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SplitFaceClusterRequestDto>,
) -> Result<Json<SplitFaceClusterResponseDto>, ApiError> {
    state
        .service
        .split_face_cluster(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/faces/reject",
    operation_id = "rejectFaces",
    request_body = RejectFacesRequestDto,
    responses(
        (status = 200, body = RejectFacesResponseDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn reject_faces(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RejectFacesRequestDto>,
) -> Result<Json<RejectFacesResponseDto>, ApiError> {
    state
        .service
        .reject_faces(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-people-searches",
    operation_id = "searchPhotosOfPerson",
    request_body = PhotoSearchRequestDto,
    responses(
        (status = 200, body = PhotoSearchResponseDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn search_photos_of_person(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoSearchRequestDto>,
) -> Result<Json<PhotoSearchResponseDto>, ApiError> {
    state
        .service
        .search_photos_of_person(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    get,
    path = "/api/v1/faces/{faceId}",
    operation_id = "getFaceDetail",
    params(("faceId" = String, Path)),
    responses(
        (status = 200, body = FaceDetailDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_face_detail(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(face_id): Path<String>,
) -> Result<Json<FaceDetailDto>, ApiError> {
    state
        .service
        .face_detail(&face_id)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// A JPEG of one face, cut in memory from the reduced image of its photo.
#[utoipa::path(
    get,
    path = "/api/v1/faces/{faceId}/crop",
    operation_id = "getFaceCrop",
    params(("faceId" = String, Path), FaceCropQuery),
    responses(
        (status = 200, description = "Face crop (JPEG)", content_type = "image/jpeg"),
        (status = 404, description = "No such face", body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_face_crop(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(face_id): Path<String>,
    Query(query): Query<FaceCropQuery>,
) -> Result<impl IntoResponse, ApiError> {
    state
        .service
        .face_crop(&face_id, query.edge)
        .await
        .map(|bytes| {
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "image/jpeg")],
                bytes,
            )
        })
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
