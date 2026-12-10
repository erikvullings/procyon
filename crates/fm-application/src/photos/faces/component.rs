//! The faces component as the hosts see it: status, opt-in, download and removal (task 0427).
//!
//! The pack catalogue, licences and verification live in `fm-semantic-components`; this module
//! drives the download (an injectable [`FaceModelDownloader`], so no test touches the network) and
//! maps state to DTOs.

use std::time::Duration;

use async_trait::async_trait;
use fm_semantic_components::{
    FaceModelFile, FaceModelRole, FacePack, FacePackId, FacesComponent, FacesComponentError,
    FacesComponentStatus, InstalledFaceModels,
};
use fm_transport_dto::{
    FaceLicenceAcceptanceDto, FaceModelFileDto, FaceModelLicenceDto, FacePackDto, FacePackInfoDto,
    FacesComponentStatusDto,
};

use crate::error::ApplicationError;

/// Longest a single model download may take.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Fetches the bytes of a model file.
#[async_trait]
pub trait FaceModelDownloader: Send + Sync {
    /// The file's bytes, at most `limit`.
    ///
    /// # Errors
    ///
    /// A description of the network or size failure.
    async fn download(&self, file: &FaceModelFile, limit: u64) -> Result<Vec<u8>, String>;
}

/// HTTPS downloads with a size bound.
pub struct HttpFaceModelDownloader {
    client: reqwest::Client,
}

impl HttpFaceModelDownloader {
    /// A downloader with a fresh client.
    ///
    /// # Errors
    ///
    /// The client could not be built.
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(DOWNLOAD_TIMEOUT)
                .build()
                .map_err(|error| error.to_string())?,
        })
    }
}

#[async_trait]
impl FaceModelDownloader for HttpFaceModelDownloader {
    async fn download(&self, file: &FaceModelFile, limit: u64) -> Result<Vec<u8>, String> {
        if !file.source_url.starts_with("https://") {
            return Err("model sources must use https".to_owned());
        }
        let mut response = self
            .client
            .get(file.source_url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            if bytes.len() as u64 + chunk.len() as u64 > limit {
                return Err(format!("{} is larger than {limit} bytes", file.file_name));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

/// Downloads the files of the enabled pack that are missing, verifies each against its pinned
/// checksum and marks the pack installed.
///
/// # Errors
///
/// A rejection for "not turned on" or "no pinned checksum", `ProviderUnavailable` for a failed
/// download, `InvalidRequest` for a checksum mismatch.
pub async fn download_and_install(
    component: &FacesComponent,
    downloader: &dyn FaceModelDownloader,
) -> Result<InstalledFaceModels, ApplicationError> {
    for file in component.pending_files().map_err(component_error)? {
        let limit = file
            .approximate_bytes
            .saturating_mul(2)
            .clamp(1024 * 1024, fm_semantic_components::MAX_FACE_MODEL_BYTES);
        let bytes = downloader.download(&file, limit).await.map_err(|error| {
            tracing::warn!(%error, model = file.file_name, "face model download failed");
            ApplicationError::ProviderUnavailable
        })?;
        component
            .store_file(&file, &bytes)
            .map_err(component_error)?;
    }
    component.finish_install().map_err(component_error)
}

/// Maps a component failure to a host error.
pub(crate) fn component_error(error: FacesComponentError) -> ApplicationError {
    match error {
        FacesComponentError::LicenceNotAccepted(_)
        | FacesComponentError::NotEnabled
        | FacesComponentError::RemovalPending => {
            ApplicationError::InvalidRequest(error.to_string())
        }
        FacesComponentError::NotPinned(_) | FacesComponentError::ChecksumMismatch(_) => {
            ApplicationError::InvalidRequest(error.to_string())
        }
        FacesComponentError::Erase(_)
        | FacesComponentError::Corrupt(_)
        | FacesComponentError::Io(_) => {
            tracing::warn!(%error, "faces component failed");
            ApplicationError::Internal
        }
    }
}

/// The pack as a DTO.
#[must_use]
pub(crate) fn pack_dto(id: FacePackDto) -> FacePackId {
    match id {
        FacePackDto::Default => FacePackId::Default,
        FacePackDto::HigherAccuracy => FacePackId::HigherAccuracy,
    }
}

fn pack_id_dto(id: FacePackId) -> FacePackDto {
    match id {
        FacePackId::Default => FacePackDto::Default,
        FacePackId::HigherAccuracy => FacePackDto::HigherAccuracy,
    }
}

fn file_dto(file: &FaceModelFile) -> FaceModelFileDto {
    FaceModelFileDto {
        role: match file.role {
            FaceModelRole::Detector => "detector",
            FaceModelRole::Recogniser => "recogniser",
        }
        .to_owned(),
        name: file.name.to_owned(),
        approximate_bytes: file.approximate_bytes,
        licence: FaceModelLicenceDto {
            identifier: file.licence.identifier.to_owned(),
            url: file.licence.url.to_owned(),
            revision: file.licence.revision.to_owned(),
            non_commercial: file.licence.non_commercial,
            verified: file.licence.verified,
        },
    }
}

fn pack_info(pack: &FacePack) -> FacePackInfoDto {
    FacePackInfoDto {
        id: pack_id_dto(pack.id),
        label: pack.label.to_owned(),
        requires_licence_acceptance: pack.requires_licence_acceptance,
        installable: pack.files().iter().all(|file| file.sha256.is_some()),
        files: pack.files().iter().map(|file| file_dto(file)).collect(),
    }
}

/// The component's state as a DTO.
#[must_use]
pub(crate) fn status_dto(
    component: &FacesComponent,
    status: FacesComponentStatus,
    worker_ready: bool,
    cluster_count: u64,
) -> FacesComponentStatusDto {
    FacesComponentStatusDto {
        packs: component.packs().iter().map(pack_info).collect(),
        enabled: status.enabled.map(pack_id_dto),
        installed: status.installed.map(pack_id_dto),
        removal_pending: status.removal_pending,
        worker_ready,
        licence_acceptances: status
            .licence_acceptances
            .into_iter()
            .map(|acceptance| FaceLicenceAcceptanceDto {
                pack: pack_id_dto(acceptance.pack),
                user: acceptance.user,
                licence_revision: acceptance.licence_revision,
                accepted_at_ms: acceptance.accepted_at_ms,
            })
            .collect(),
        cluster_count,
    }
}
