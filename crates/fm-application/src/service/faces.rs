//! The `FileManagerService` capabilities for face recognition (task 0427).
//!
//! The behaviour lives in [`crate::photos::faces`]; these methods resolve the data root and the
//! lazily composed photo capability and delegate. The component lifecycle (status, opt-in,
//! download, removal) needs only the semantic-data root; the people list needs the photo index.

use std::sync::Arc;

use fm_semantic_components::{FacesComponent, LicenceAcceptanceInput, SemanticDataRoot};
use fm_transport_dto::{
    EnableFacesRequestDto, FaceClusterPageDto, FaceDetailDto, FacesComponentStatusDto,
    ListFaceClustersRequestDto, MergeFaceClustersRequestDto, NameFaceClusterRequestDto,
    PhotoSearchRequestDto, PhotoSearchResponseDto, RejectFacesRequestDto, RejectFacesResponseDto,
    RemoveFacesResponseDto, SplitFaceClusterRequestDto, SplitFaceClusterResponseDto,
};

use super::*;
use crate::photos::faces::component::{
    FaceModelDownloader, HttpFaceModelDownloader, component_error, download_and_install, pack_dto,
    status_dto,
};
use crate::photos::host::photos_unavailable;

impl FileManagerService {
    /// Fetches face model files through `downloader` instead of HTTPS (tests).
    #[must_use]
    pub fn with_face_model_downloader(mut self, downloader: Arc<dyn FaceModelDownloader>) -> Self {
        self.face_model_downloader = Some(downloader);
        self
    }

    async fn faces_component(&self) -> Result<FacesComponent, ApplicationError> {
        let root = self
            .photo_data_root()
            .await
            .ok_or_else(photos_unavailable)?;
        Ok(FacesComponent::new(&SemanticDataRoot::new(root)))
    }

    /// The state of the optional faces component: packs with licences, what the person turned on,
    /// what is installed and whether the worker has the models loaded.
    pub async fn faces_status(&self) -> Result<FacesComponentStatusDto, ApplicationError> {
        let component = self.faces_component().await?;
        let status = component.status().map_err(component_error)?;
        let (worker_ready, clusters) = match self.photo_capability().await {
            Ok(capability) => (
                capability.faces_ready().await,
                capability.faces_cluster_count(),
            ),
            Err(_) => (false, 0),
        };
        Ok(status_dto(&component, status, worker_ready, clusters))
    }

    /// Turns a pack on. A pack with a restrictive licence needs `acceptLicence`; the acceptance is
    /// recorded for the current user. Downloading is a separate call.
    pub async fn enable_faces(
        &self,
        request: EnableFacesRequestDto,
    ) -> Result<FacesComponentStatusDto, ApplicationError> {
        let component = self.faces_component().await?;
        let user = current_user();
        let acceptance = request.accept_licence.then(|| LicenceAcceptanceInput {
            user: &user,
            at_ms: now_ms(),
        });
        component
            .enable(pack_dto(request.pack), acceptance)
            .map_err(component_error)?;
        self.faces_status().await
    }

    /// Downloads and verifies the models of the enabled pack.
    pub async fn install_faces(&self) -> Result<FacesComponentStatusDto, ApplicationError> {
        let component = self.faces_component().await?;
        let downloader: Arc<dyn FaceModelDownloader> = match &self.face_model_downloader {
            Some(downloader) => Arc::clone(downloader),
            None => Arc::new(HttpFaceModelDownloader::new().map_err(|error| {
                tracing::warn!(%error, "no HTTP client for face models");
                ApplicationError::ProviderUnavailable
            })?),
        };
        download_and_install(&component, downloader.as_ref()).await?;
        self.faces_status().await
    }

    /// Removes the component: all face data (rows, names, vectors) first, then the models.
    pub async fn remove_faces(&self) -> Result<RemoveFacesResponseDto, ApplicationError> {
        let component = self.faces_component().await?;
        // Data first: the worker must still have the face models loaded to confirm the deletion.
        let worker_data_erased = match self.photo_capability().await {
            Ok(capability) => capability.erase_faces().await?,
            // No photo index: there is no face data.
            Err(_) => true,
        };
        component.remove(&AlreadyErased).map_err(component_error)?;
        Ok(RemoveFacesResponseDto { worker_data_erased })
    }

    /// A page of face clusters.
    pub async fn face_clusters(
        &self,
        request: ListFaceClustersRequestDto,
    ) -> Result<FaceClusterPageDto, ApplicationError> {
        self.photo_capability().await?.face_clusters(request)
    }

    /// Names a face cluster; the name applies to all its faces.
    pub async fn name_face_cluster(
        &self,
        request: NameFaceClusterRequestDto,
    ) -> Result<(), ApplicationError> {
        self.photo_capability().await?.name_face_cluster(request)
    }

    /// Merges face clusters.
    pub async fn merge_face_clusters(
        &self,
        request: MergeFaceClustersRequestDto,
    ) -> Result<(), ApplicationError> {
        self.photo_capability().await?.merge_face_clusters(request)
    }

    /// Splits faces out of a cluster.
    pub async fn split_face_cluster(
        &self,
        request: SplitFaceClusterRequestDto,
    ) -> Result<SplitFaceClusterResponseDto, ApplicationError> {
        self.photo_capability().await?.split_face_cluster(request)
    }

    /// Rejects faces or a whole cluster ("not a face").
    pub async fn reject_faces(
        &self,
        request: RejectFacesRequestDto,
    ) -> Result<RejectFacesResponseDto, ApplicationError> {
        self.photo_capability().await?.reject_faces(request)
    }

    /// Where a face is.
    pub async fn face_detail(&self, face_id: &str) -> Result<FaceDetailDto, ApplicationError> {
        self.photo_capability().await?.face_detail(face_id)
    }

    /// A JPEG of one face, cut in memory from the reduced image of its photo.
    pub async fn face_crop(
        &self,
        face_id: &str,
        edge: Option<u32>,
    ) -> Result<Vec<u8>, ApplicationError> {
        self.photo_capability()
            .await?
            .face_crop(face_id, edge)
            .await
    }

    /// Photos with the person a query names ("Anna").
    pub async fn search_photos_of_person(
        &self,
        request: PhotoSearchRequestDto,
    ) -> Result<PhotoSearchResponseDto, ApplicationError> {
        self.photo_capability()
            .await?
            .search_photos_of_person(request)
    }
}

/// The face data was erased before the files go (see [`FileManagerService::remove_faces`]).
struct AlreadyErased;

impl fm_semantic_components::FaceDataEraser for AlreadyErased {
    fn erase_all_face_data(&self) -> Result<(), String> {
        Ok(())
    }
}

fn current_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "local-user".to_owned())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}
