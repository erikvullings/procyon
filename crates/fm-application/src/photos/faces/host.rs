//! Host-facing operations of the people list: wire types in, wire types out (task 0427).

use fm_transport_dto::{
    FaceClusterDto, FaceClusterPageDto, FaceDetailDto, ListFaceClustersRequestDto,
    MergeFaceClustersRequestDto, NameFaceClusterRequestDto, PhotoSearchHitDto,
    PhotoSearchRequestDto, PhotoSearchResponseDto, RejectFacesRequestDto, RejectFacesResponseDto,
    SplitFaceClusterRequestDto, SplitFaceClusterResponseDto,
};
use tokio_util::sync::CancellationToken;

use super::service::FaceServiceError;
use super::{ClusterId, ClusterSummary};
use crate::error::ApplicationError;
use crate::photos::capability::PhotoCapability;

/// Most face ids one edit may carry.
const MAX_EDIT_FACES: usize = 500;
/// Most clusters one merge may take.
const MAX_MERGE_SOURCES: usize = 200;

fn face_error(error: FaceServiceError) -> ApplicationError {
    match error {
        FaceServiceError::NotFound => ApplicationError::NotFound,
        FaceServiceError::NoConsent => ApplicationError::PermissionDenied,
        FaceServiceError::Invalid(message) => ApplicationError::InvalidRequest(message.to_owned()),
        FaceServiceError::Cancelled => ApplicationError::OperationCancelled,
        FaceServiceError::Store(_) | FaceServiceError::Backend(_) | FaceServiceError::Image(_) => {
            tracing::warn!(%error, "people operation failed");
            ApplicationError::Internal
        }
    }
}

fn cluster_dto(cluster: ClusterSummary) -> FaceClusterDto {
    FaceClusterDto {
        id: cluster.id.0,
        name: cluster.name,
        suggested_name: cluster.suggested_name,
        face_count: cluster.face_count as u64,
        photo_count: cluster.photo_count as u64,
        sample_face_ids: cluster.sample_face_ids,
    }
}

fn check_faces(ids: &[String]) -> Result<(), ApplicationError> {
    if ids.len() > MAX_EDIT_FACES {
        return Err(ApplicationError::InvalidRequest(format!(
            "at most {MAX_EDIT_FACES} faces per request"
        )));
    }
    Ok(())
}

impl PhotoCapability {
    /// Whether the worker has the face models loaded.
    pub(crate) async fn faces_ready(&self) -> bool {
        self.faces.ready().await
    }

    /// Clusters in the index.
    pub(crate) fn faces_cluster_count(&self) -> u64 {
        self.store.cluster_count().map_or(0, |count| count as u64)
    }

    /// Erases every face row, name and vector (component removal). Returns whether the worker
    /// confirmed the deletion of the vectors.
    pub(crate) async fn erase_faces(&self) -> Result<bool, ApplicationError> {
        self.faces.erase_all().await.map_err(|error| {
            tracing::warn!(%error, "erasing face data failed");
            ApplicationError::Internal
        })
    }

    /// A page of face clusters, largest first.
    pub(crate) fn face_clusters(
        &self,
        request: ListFaceClustersRequestDto,
    ) -> Result<FaceClusterPageDto, ApplicationError> {
        let page = self
            .faces
            .list_clusters(
                request.offset as usize,
                request.limit.map_or(50, |limit| limit as usize),
            )
            .map_err(face_error)?;
        Ok(FaceClusterPageDto {
            clusters: page.clusters.into_iter().map(cluster_dto).collect(),
            total: page.total as u64,
        })
    }

    /// Names (or clears the name of) a cluster.
    pub(crate) fn name_face_cluster(
        &self,
        request: NameFaceClusterRequestDto,
    ) -> Result<(), ApplicationError> {
        self.faces
            .name_cluster(ClusterId(request.cluster_id), request.name.as_deref())
            .map_err(face_error)
    }

    /// Merges clusters into a target.
    pub(crate) fn merge_face_clusters(
        &self,
        request: MergeFaceClustersRequestDto,
    ) -> Result<(), ApplicationError> {
        if request.source_ids.len() > MAX_MERGE_SOURCES {
            return Err(ApplicationError::InvalidRequest(format!(
                "at most {MAX_MERGE_SOURCES} clusters per merge"
            )));
        }
        let sources: Vec<ClusterId> = request.source_ids.into_iter().map(ClusterId).collect();
        self.faces
            .merge_clusters(ClusterId(request.target_id), &sources)
            .map_err(face_error)
    }

    /// Moves faces into a new cluster.
    pub(crate) fn split_face_cluster(
        &self,
        request: SplitFaceClusterRequestDto,
    ) -> Result<SplitFaceClusterResponseDto, ApplicationError> {
        check_faces(&request.face_ids)?;
        let created = self
            .faces
            .split_cluster(ClusterId(request.cluster_id), &request.face_ids)
            .map_err(face_error)?;
        Ok(SplitFaceClusterResponseDto {
            cluster_id: created.0,
        })
    }

    /// Rejects faces, or a whole cluster.
    pub(crate) fn reject_faces(
        &self,
        request: RejectFacesRequestDto,
    ) -> Result<RejectFacesResponseDto, ApplicationError> {
        check_faces(&request.face_ids)?;
        let rejected = match request.cluster_id {
            Some(cluster) if request.face_ids.is_empty() => self
                .faces
                .reject_cluster(ClusterId(cluster))
                .map_err(face_error)?,
            None if !request.face_ids.is_empty() => self
                .faces
                .reject_faces(&request.face_ids)
                .map_err(face_error)?,
            _ => {
                return Err(ApplicationError::InvalidRequest(
                    "give either faceIds or clusterId".to_owned(),
                ));
            }
        };
        Ok(RejectFacesResponseDto {
            rejected: rejected as u64,
        })
    }

    /// Where a face is.
    pub(crate) fn face_detail(&self, face_id: &str) -> Result<FaceDetailDto, ApplicationError> {
        let face = self
            .store
            .face(face_id)
            .map_err(|error| face_error(error.into()))?
            .ok_or(ApplicationError::NotFound)?;
        Ok(FaceDetailDto {
            face_id: face.face_id,
            location: face.location.into(),
            cluster_id: face.cluster.map(|cluster| cluster.0),
            x: face.bounds.x,
            y: face.bounds.y,
            width: face.bounds.width,
            height: face.bounds.height,
            xmp_name: face.xmp_name,
        })
    }

    /// A JPEG of one face, cut from the reduced image of its photo.
    pub(crate) async fn face_crop(
        &self,
        face_id: &str,
        edge: Option<u32>,
    ) -> Result<Vec<u8>, ApplicationError> {
        self.faces
            .face_crop(face_id, edge, &CancellationToken::new())
            .await
            .map_err(face_error)
    }

    /// Photos of the person the query names.
    pub(crate) fn search_photos_of_person(
        &self,
        request: PhotoSearchRequestDto,
    ) -> Result<PhotoSearchResponseDto, ApplicationError> {
        let limit = request.limit.unwrap_or(50).clamp(1, 200) as usize;
        let hits = self
            .faces
            .search_people(&request.query, limit)
            .map_err(|error| face_error(error.into()))?;
        Ok(PhotoSearchResponseDto {
            hits: hits
                .into_iter()
                .map(|hit| PhotoSearchHitDto {
                    location: hit.location.into(),
                    score: hit.score,
                })
                .collect(),
        })
    }
}
