//! IPC adapter of the photo vectors (task 0425): protocol messages in, [`PhotoVectorService`]
//! calls out. The worker sees opaque photo ids and bounded image bytes only.

use fm_semantic_protocol::v1;
use tokio_util::sync::CancellationToken;

/// A blocking photo-vector backend the server runs on a blocking thread.
pub trait WorkerPhotoBackend: Send + Sync {
    /// Executes one operation for the request's scope.
    ///
    /// # Errors
    ///
    /// A typed protocol error.
    fn execute(
        &self,
        scope: &v1::ResourceScope,
        operation: v1::photo_vector_request::Operation,
        cancellation: &CancellationToken,
    ) -> Result<v1::PhotoVectorResponse, v1::ProtocolError>;
}

#[cfg(feature = "zvec")]
mod service {
    use super::{CancellationToken, WorkerPhotoBackend, v1};
    use crate::photo_vectors::{
        MAX_PHOTO_SEARCH_RESULTS, PhotoImage, PhotoVectorError, PhotoVectorService,
    };
    use crate::protocol_error;

    fn map_error(error: PhotoVectorError) -> v1::ProtocolError {
        match error {
            PhotoVectorError::Cancelled => {
                protocol_error(v1::ErrorCode::Cancelled, "photo operation cancelled")
            }
            PhotoVectorError::Invalid(reason) => {
                protocol_error(v1::ErrorCode::InvalidRequest, reason)
            }
            PhotoVectorError::Storage(
                crate::semantic_storage::StorageError::InvalidIdentifier(field),
            ) => protocol_error(
                v1::ErrorCode::InvalidRequest,
                format!("invalid identifier: {field}"),
            ),
            PhotoVectorError::Embedding(_) => protocol_error(
                v1::ErrorCode::Internal,
                "the local model could not embed the input",
            ),
            PhotoVectorError::DimensionMismatch { .. }
            | PhotoVectorError::Storage(_)
            | PhotoVectorError::Zvec(_) => {
                protocol_error(v1::ErrorCode::Internal, "the photo index failed")
            }
        }
    }

    #[cfg(feature = "faces")]
    fn faces_unavailable() -> v1::ProtocolError {
        protocol_error(
            v1::ErrorCode::Unavailable,
            "the faces component is not installed",
        )
    }

    impl WorkerPhotoBackend for PhotoVectorService {
        fn execute(
            &self,
            scope: &v1::ResourceScope,
            operation: v1::photo_vector_request::Operation,
            cancellation: &CancellationToken,
        ) -> Result<v1::PhotoVectorResponse, v1::ProtocolError> {
            use v1::photo_vector_request::Operation;
            use v1::photo_vector_response::Result as Outcome;
            let (tenant, library) = (scope.tenant_id.as_str(), scope.library_id.as_str());
            let result = match operation {
                Operation::Embed(embed) => {
                    self.embed_photo(
                        tenant,
                        library,
                        &PhotoImage {
                            photo_id: &embed.photo_id,
                            media_type: &embed.media_type,
                            modified_at_ms: embed.modified_at_ms,
                            bytes: &embed.content,
                        },
                        cancellation,
                    )
                    .map_err(map_error)?;
                    Outcome::Embedded(v1::PhotoEmbedded {
                        photo_id: embed.photo_id,
                    })
                }
                Operation::TextEmbed(embed) => {
                    self.embed_caption(tenant, library, &embed.photo_id, &embed.text, cancellation)
                        .map_err(map_error)?;
                    Outcome::Embedded(v1::PhotoEmbedded {
                        photo_id: embed.photo_id,
                    })
                }
                Operation::Delete(delete) => {
                    let removed = self
                        .store()
                        .delete(tenant, library, &delete.photo_ids)
                        .map_err(map_error)?;
                    Outcome::Deleted(v1::PhotoDeleted {
                        removed: u32::try_from(removed).unwrap_or(u32::MAX),
                    })
                }
                Operation::Search(search) => {
                    let maximum = usize::try_from(search.maximum_results)
                        .unwrap_or(MAX_PHOTO_SEARCH_RESULTS)
                        .clamp(1, MAX_PHOTO_SEARCH_RESULTS);
                    let hits = self
                        .search_text(tenant, library, &search.query, maximum, cancellation)
                        .map_err(map_error)?;
                    Outcome::Results(v1::PhotoSearchResults {
                        hits: hits
                            .into_iter()
                            .map(|hit| v1::PhotoHit {
                                photo_id: hit.photo_id,
                                score: hit.score,
                            })
                            .collect(),
                    })
                }
                Operation::Neighbours(request) => {
                    let maximum = usize::try_from(request.maximum_results)
                        .unwrap_or(MAX_PHOTO_SEARCH_RESULTS)
                        .clamp(1, MAX_PHOTO_SEARCH_RESULTS - 1);
                    let hits = self
                        .neighbours(tenant, library, &request.photo_id, maximum)
                        .map_err(map_error)?;
                    Outcome::Results(v1::PhotoSearchResults {
                        hits: hits
                            .into_iter()
                            .map(|hit| v1::PhotoHit {
                                photo_id: hit.photo_id,
                                score: hit.score,
                            })
                            .collect(),
                    })
                }
                Operation::LabelScores(request) => {
                    let rows = self
                        .score_labels(
                            tenant,
                            library,
                            &request.photo_ids,
                            &request.labels,
                            cancellation,
                        )
                        .map_err(map_error)?;
                    Outcome::LabelScores(v1::PhotoLabelScoreResults {
                        rows: rows
                            .into_iter()
                            .map(|row| v1::PhotoLabelScoreRow {
                                photo_id: row.photo_id,
                                scores: row.scores,
                            })
                            .collect(),
                    })
                }
                Operation::Cluster(request) => {
                    let clusters = self
                        .cluster_photos(
                            tenant,
                            library,
                            &crate::photo_clusters::PhotoClusterRequest {
                                photo_ids: request.photo_ids,
                                features: crate::photo_clusters::ClusterFeatures {
                                    image_weight: request.image_weight,
                                    extras: request
                                        .extra_features
                                        .into_iter()
                                        .map(|row| (row.photo_id, row.values))
                                        .collect(),
                                },
                                min_clusters: request.min_clusters as usize,
                                max_clusters: request.max_clusters as usize,
                                max_iterations: request.max_iterations as usize,
                                seed: request.seed,
                            },
                            cancellation,
                        )
                        .map_err(map_error)?;
                    Outcome::Clusters(v1::PhotoClusterResults {
                        cluster_count: u32::try_from(clusters.clusters()).unwrap_or(u32::MAX),
                        assignments: clusters
                            .assignments
                            .into_iter()
                            .zip(clusters.coordinates)
                            .map(|((photo_id, cluster), (x, y))| v1::PhotoClusterAssignment {
                                photo_id,
                                cluster,
                                x,
                                y,
                            })
                            .collect(),
                        representatives: clusters.representatives,
                    })
                }
                #[cfg(feature = "faces")]
                Operation::FaceDetect(detect) => {
                    let faces = self.faces().ok_or_else(faces_unavailable)?;
                    let stored = faces
                        .detect(
                            tenant,
                            library,
                            &detect.photo_id,
                            &detect.content,
                            detect.previous_faces as usize,
                            cancellation,
                        )
                        .map_err(map_error)?;
                    Outcome::FaceDetections(v1::FaceDetections {
                        faces: stored
                            .into_iter()
                            .map(|face| v1::FaceDetection {
                                face_id: face.face_id,
                                x: face.bounds.x,
                                y: face.bounds.y,
                                width: face.bounds.width,
                                height: face.bounds.height,
                                score: face.score,
                            })
                            .collect(),
                    })
                }
                #[cfg(feature = "faces")]
                Operation::FaceNeighbours(request) => {
                    let faces = self.faces().ok_or_else(faces_unavailable)?;
                    let maximum = usize::try_from(request.maximum_results)
                        .unwrap_or(MAX_PHOTO_SEARCH_RESULTS)
                        .clamp(1, MAX_PHOTO_SEARCH_RESULTS - 1);
                    let hits = faces
                        .neighbours(tenant, library, &request.face_id, maximum)
                        .map_err(map_error)?;
                    Outcome::Results(v1::PhotoSearchResults {
                        hits: hits
                            .into_iter()
                            .map(|hit| v1::PhotoHit {
                                photo_id: hit.photo_id,
                                score: hit.score,
                            })
                            .collect(),
                    })
                }
                #[cfg(feature = "faces")]
                Operation::FaceDelete(delete) => {
                    let faces = self.faces().ok_or_else(faces_unavailable)?;
                    let removed = faces
                        .delete(tenant, library, &delete.face_ids)
                        .map_err(map_error)?;
                    Outcome::Deleted(v1::PhotoDeleted {
                        removed: u32::try_from(removed).unwrap_or(u32::MAX),
                    })
                }
                #[cfg(not(feature = "faces"))]
                Operation::FaceDetect(_)
                | Operation::FaceNeighbours(_)
                | Operation::FaceDelete(_) => {
                    return Err(protocol_error(
                        v1::ErrorCode::Unavailable,
                        "face recognition is not built into this worker",
                    ));
                }
                Operation::Status(_) => {
                    let status = self.store().status(tenant, library).map_err(map_error)?;
                    Outcome::Status(v1::PhotoVectorStatus {
                        model: self.model().to_owned(),
                        dimensions: u32::try_from(self.store().dimensions()).unwrap_or(u32::MAX),
                        stored: status.stored,
                        collection_schema_version: status.collection_schema_version,
                        images: self.images_enabled(),
                        #[cfg(feature = "faces")]
                        faces: self.faces().is_some(),
                        #[cfg(not(feature = "faces"))]
                        faces: false,
                    })
                }
            };
            Ok(v1::PhotoVectorResponse {
                result: Some(result),
            })
        }
    }
}
