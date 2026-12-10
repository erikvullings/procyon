//! The host-facing operations of the photo capability: wire types in, wire types out (task 0425).
//!
//! `FileManagerService` only delegates here, so the HTTP and Tauri hosts share one behaviour.

use std::sync::Arc;
use std::time::Duration;

use fm_domain::Location;
use fm_metadata::{FaceRegion, RegionKind};
use fm_transport_dto::{
    PhotoCaptionResetRequestDto, PhotoCaptionResetResponseDto, PhotoDescriptionOriginDto,
    PhotoEstimateBasisDto, PhotoEstimateDto, PhotoExclusionResponseDto, PhotoFailureDto,
    PhotoFailuresPageDto, PhotoFieldSourceDto, PhotoGenerationMethodDto, PhotoJobProgressDto,
    PhotoJobStatusDto, PhotoLocationRequestDto, PhotoOrphansPageDto, PhotoOrphansRequestDto,
    PhotoRecordDto, PhotoRecordResponseDto, PhotoRegionDto, PhotoRegionKindDto,
    PhotoRootRequestDto, PhotoSearchHitDto, PhotoSearchRequestDto, PhotoSearchResponseDto,
    PhotoSourcedTextDto, PhotoStageRunsDto, PhotoStageTimingDto, PhotoTagOriginDto,
    PhotoUnavailableReasonDto, PhotoUnavailableStageDto, StartPhotoJobResponseDto,
};
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

use super::capability::PhotoCapability;
use super::estimate::{EstimateBasis, PhotoEstimate};
use super::job::{
    PhotoJobOptions, PhotoJobProgress, PhotoJobStatus, StageTiming, UnavailableStage,
};
use super::model::{FieldSource, GenerationMethod, PhotoRecord, Sourced};
use super::stage::UnavailableReason;
use super::vectors::{PhotoVectorError, fuse_photo_hits};

/// Photos put through the stages and timed when an estimate has no earlier timings.
const ESTIMATE_SAMPLE: usize = 3;

/// The rejection for a host without a usable semantic library.
#[must_use]
pub(crate) fn photos_unavailable() -> ApplicationError {
    ApplicationError::Rejected(Rejection::new(
        reason::PHOTOS_UNAVAILABLE,
        "Photo annotation needs a semantic library with a data folder.",
    ))
}

fn search_unavailable() -> ApplicationError {
    ApplicationError::Rejected(Rejection::new(
        reason::PHOTO_SEARCH_UNAVAILABLE,
        "Searching photos by what they show needs an EmbeddingGemma 2 library with image embeddings.",
    ))
}

impl PhotoCapability {
    /// Starts a job over a folder.
    pub(crate) fn start_job(
        &self,
        request: PhotoRootRequestDto,
    ) -> Result<StartPhotoJobResponseDto, ApplicationError> {
        let options = PhotoJobOptions {
            captions: request.captions,
        };
        self.annotations
            .start_with(request.root.into(), options)
            .map(|job_id| StartPhotoJobResponseDto { job_id })
    }

    /// What a run over a folder would take.
    pub(crate) async fn estimate(
        &self,
        request: PhotoRootRequestDto,
    ) -> Result<PhotoEstimateDto, ApplicationError> {
        let options = PhotoJobOptions {
            captions: request.captions,
        };
        let root: Location = request.root.into();
        self.annotations
            .estimate_with(&root, ESTIMATE_SAMPLE, options)
            .await
            .map(estimate_dto)
    }

    /// The progress of a job.
    pub(crate) fn progress(&self, job_id: Uuid) -> Result<PhotoJobProgressDto, ApplicationError> {
        self.annotations
            .progress(job_id)
            .map(|progress| progress_dto(job_id, progress))
    }

    /// A page of a job's failures.
    pub(crate) fn failures(
        &self,
        job_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<PhotoFailuresPageDto, ApplicationError> {
        self.annotations
            .failures(job_id, offset, limit)
            .map(|page| PhotoFailuresPageDto {
                job_id,
                offset: page.offset,
                limit: page.limit,
                total: page.total,
                has_more: page.has_more,
                failures: page
                    .items
                    .into_iter()
                    .map(|failure| PhotoFailureDto {
                        location: failure.location.into(),
                        stage: failure.stage,
                        message: failure.message,
                    })
                    .collect(),
            })
    }

    /// Stops a job.
    pub(crate) fn cancel(&self, job_id: Uuid) -> Result<(), ApplicationError> {
        self.annotations.cancel(job_id)
    }

    /// What the index holds for a photo.
    pub(crate) fn record(
        &self,
        request: PhotoLocationRequestDto,
    ) -> Result<PhotoRecordResponseDto, ApplicationError> {
        let photo: Location = request.location.into();
        let record = self.annotations.record(&photo)?;
        if record.is_some() {
            // Looking at a photo's details means it matters (task 0433): it is captioned early.
            self.note_interest(std::slice::from_ref(&photo));
        }
        Ok(PhotoRecordResponseDto {
            record: record.map(record_dto),
        })
    }

    /// Records that the person opened or searched for these photos.
    fn note_interest(&self, photos: &[Location]) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
            });
        if let Err(error) = self.store.mark_interest(photos, now) {
            tracing::warn!(%error, "could not record interest in photos");
        }
    }

    /// What a write-back would add where, per photo, without writing anything (task 0428).
    pub(crate) async fn write_back_preview(
        &self,
        request: fm_transport_dto::PhotoWriteBackRequestDto,
    ) -> Result<fm_transport_dto::PhotoWriteBackPreviewDto, ApplicationError> {
        self.write_back_planner()
            .preview(request, &tokio_util::sync::CancellationToken::new())
            .await
            .map(super::write_back::preview_dto)
    }

    /// Plans a write-back: the operation request for the photos that have something to write,
    /// and the photos left out (with the reason).
    pub(crate) async fn write_back_request(
        &self,
        request: fm_transport_dto::PhotoWriteBackRequestDto,
    ) -> Result<
        (
            Option<fm_transport_dto::StartOperationRequestDto>,
            Vec<fm_transport_dto::PhotoWriteBackPhotoDto>,
        ),
        ApplicationError,
    > {
        let options = request.options.clone();
        let planned = self
            .write_back_planner()
            .preview(request, &tokio_util::sync::CancellationToken::new())
            .await?;
        let operation = super::write_back::WriteBackPlanner::operation_request(&planned, &options);
        let left_out = planned
            .into_iter()
            .filter(|planned| planned.item.is_none())
            .map(|planned| planned.photo)
            .collect();
        Ok((operation, left_out))
    }

    fn write_back_planner(&self) -> super::write_back::WriteBackPlanner {
        super::write_back::WriteBackPlanner {
            providers: Arc::clone(&self.providers),
            store: Arc::clone(&self.store),
        }
    }

    /// Takes reused captions off photos and queues a real caption for them: the next job with
    /// captions picks them up.
    pub(crate) fn reset_reused_captions(
        &self,
        request: PhotoCaptionResetRequestDto,
    ) -> Result<PhotoCaptionResetResponseDto, ApplicationError> {
        let photos: Vec<Location> = request.locations.into_iter().map(Into::into).collect();
        let reset = self
            .store
            .reset_reused_captions(&photos, super::caption::CAPTION_STAGE)
            .map_err(|error| {
                tracing::warn!(%error, "could not reset reused captions");
                ApplicationError::Internal
            })?;
        Ok(PhotoCaptionResetResponseDto {
            reset: reset as u64,
        })
    }

    /// Sidecars below a folder whose photo is gone (task 0432).
    pub(crate) fn orphans(
        &self,
        request: PhotoOrphansRequestDto,
    ) -> Result<PhotoOrphansPageDto, ApplicationError> {
        let root: Location = request.root.into();
        let limit = request.limit.unwrap_or(100).clamp(1, 500);
        let (total, orphans) = self
            .store
            .orphans_under(&root, request.offset, limit)
            .map_err(|error| {
                tracing::warn!(%error, "photo orphan list failed");
                ApplicationError::Internal
            })?;
        Ok(PhotoOrphansPageDto {
            total,
            orphans: orphans.into_iter().map(Into::into).collect(),
        })
    }

    /// Forgets the photo data (annotations and vectors) of a folder.
    pub(crate) async fn exclude_folder(
        &self,
        request: PhotoLocationRequestDto,
    ) -> Result<PhotoExclusionResponseDto, ApplicationError> {
        let folder: Location = request.location.into();
        let removed = self.annotations.exclude_folder(&folder)?.len() as u64;
        self.annotations.drain_vector_deletes().await?;
        Ok(PhotoExclusionResponseDto { removed })
    }

    /// Photos matching a text query.
    pub(crate) async fn search(
        &self,
        request: PhotoSearchRequestDto,
    ) -> Result<PhotoSearchResponseDto, ApplicationError> {
        let limit = request.limit.unwrap_or(50);
        let text = self.vectors.search_annotations(&request.query, limit);
        let text = match text {
            Ok(hits) => hits,
            Err(error) => {
                tracing::warn!(%error, "photo caption search failed");
                return Err(ApplicationError::Internal);
            }
        };
        // What the caption means: works on every library, E5 included. A worker that cannot
        // serve it must not break the other two lists.
        let meaning = match self.vectors.search_captions(&request.query, limit).await {
            Ok(hits) => hits,
            Err(PhotoVectorError::Cancelled) => return Err(ApplicationError::OperationCancelled),
            Err(error) => {
                tracing::warn!(%error, "photo caption vector search failed");
                Vec::new()
            }
        };
        // Photos of a person the person named (or XMP names), first: an exact name is the
        // strongest signal a query can give (task 0427).
        let people = match self.faces.search_people(&request.query, limit as usize) {
            Ok(hits) => hits,
            Err(error) => {
                tracing::warn!(%error, "photo person search failed");
                Vec::new()
            }
        };
        let hits = match self.vectors.search_text(&request.query, limit).await {
            Ok(visual) => fuse_photo_hits(vec![people, visual, meaning, text], limit as usize),
            // An E5 library cannot search by what photos show; captions and keywords still work.
            Err(PhotoVectorError::Unavailable)
                if !text.is_empty() || !meaning.is_empty() || !people.is_empty() =>
            {
                fuse_photo_hits(vec![people, meaning, text], limit as usize)
            }
            Err(PhotoVectorError::Unavailable) => return Err(search_unavailable()),
            Err(PhotoVectorError::Cancelled) => return Err(ApplicationError::OperationCancelled),
            Err(PhotoVectorError::Failed(message)) => {
                tracing::warn!(%message, "photo search failed");
                return Err(ApplicationError::Internal);
            }
        };
        let found: Vec<Location> = hits.iter().map(|hit| hit.location.clone()).collect();
        self.note_interest(&found);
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

fn seconds(duration: Duration) -> u64 {
    duration.as_secs()
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn unavailable_dto(stage: UnavailableStage) -> PhotoUnavailableStageDto {
    let (reason, detail) = match stage.reason {
        UnavailableReason::NeedsGemmaImageLibrary => {
            (PhotoUnavailableReasonDto::NeedsGemmaImageLibrary, None)
        }
        UnavailableReason::NeedsVisionModel => (PhotoUnavailableReasonDto::NeedsVisionModel, None),
        UnavailableReason::RemoteModelNeedsConsent => {
            (PhotoUnavailableReasonDto::RemoteModelNeedsConsent, None)
        }
        UnavailableReason::FacesUnavailable => (PhotoUnavailableReasonDto::FacesUnavailable, None),
        UnavailableReason::Other(text) => (PhotoUnavailableReasonDto::Other, Some(text)),
    };
    PhotoUnavailableStageDto {
        stage: stage.stage,
        reason,
        detail,
    }
}

fn estimate_dto(estimate: PhotoEstimate) -> PhotoEstimateDto {
    PhotoEstimateDto {
        folders: estimate.folders,
        photos: estimate.photos,
        already_done: estimate.already_done,
        pending: estimate.pending,
        truncated: estimate.truncated,
        photos_per_hour: estimate.photos_per_hour,
        estimated_seconds: estimate.estimated.map(seconds),
        basis: match estimate.basis {
            EstimateBasis::PreviousRuns => PhotoEstimateBasisDto::PreviousRuns,
            EstimateBasis::Sample => PhotoEstimateBasisDto::Sample,
            EstimateBasis::Unknown => PhotoEstimateBasisDto::Unknown,
        },
        unavailable_stages: estimate
            .unavailable_stages
            .into_iter()
            .map(unavailable_dto)
            .collect(),
    }
}

fn timing_dto(timing: StageTiming) -> PhotoStageTimingDto {
    PhotoStageTimingDto {
        mean_millis: timing.mean().map(millis),
        serial_photos_per_hour: timing.serial_photos_per_hour(),
        total_millis: millis(timing.total),
        runs: timing.runs,
        stage: timing.stage,
    }
}

fn progress_dto(job_id: Uuid, progress: PhotoJobProgress) -> PhotoJobProgressDto {
    PhotoJobProgressDto {
        job_id,
        status: match progress.status {
            PhotoJobStatus::Running => PhotoJobStatusDto::Running,
            PhotoJobStatus::Completed => PhotoJobStatusDto::Completed,
            PhotoJobStatus::Cancelled => PhotoJobStatusDto::Cancelled,
        },
        discovered: progress.discovered,
        skipped_unchanged: progress.skipped_unchanged,
        processed: progress.processed,
        failed: progress.failed,
        xmp_imported: progress.xmp_imported,
        removed: progress.removed,
        skipped_folders: progress.skipped_folders,
        stage_runs: progress
            .stage_runs
            .into_iter()
            .map(|(stage, runs)| PhotoStageRunsDto { stage, runs })
            .collect(),
        stage_timings: progress.stage_timings.into_iter().map(timing_dto).collect(),
        unavailable_stages: progress
            .unavailable_stages
            .into_iter()
            .map(unavailable_dto)
            .collect(),
        photos_per_hour: progress.photos_per_hour,
        estimated_remaining_seconds: progress.estimated_remaining.map(seconds),
        captions_pending: progress.deferred_pending,
    }
}

const fn source_dto(source: FieldSource) -> PhotoFieldSourceDto {
    match source {
        FieldSource::Xmp => PhotoFieldSourceDto::Xmp,
        FieldSource::Generated => PhotoFieldSourceDto::Generated,
    }
}

fn texts(values: Vec<Sourced<String>>) -> Vec<PhotoSourcedTextDto> {
    values
        .into_iter()
        .map(|sourced| PhotoSourcedTextDto {
            value: sourced.value,
            source: source_dto(sourced.source),
        })
        .collect()
}

fn region_dto(face: Sourced<FaceRegion>) -> PhotoRegionDto {
    let region = face.value;
    PhotoRegionDto {
        name: region.name,
        kind: match region.kind {
            RegionKind::Face => PhotoRegionKindDto::Face,
            RegionKind::Pet => PhotoRegionKindDto::Pet,
            RegionKind::Focus => PhotoRegionKindDto::Focus,
            RegionKind::BarCode => PhotoRegionKindDto::BarCode,
            RegionKind::Other(_) => PhotoRegionKindDto::Other,
        },
        x: region.area.x,
        y: region.area.y,
        w: region.area.w,
        h: region.area.h,
        source: source_dto(face.source),
    }
}

fn record_dto(record: PhotoRecord) -> PhotoRecordDto {
    PhotoRecordDto {
        location: record.location.into(),
        description: record.description.map(|description| PhotoSourcedTextDto {
            value: description.value,
            source: source_dto(description.source),
        }),
        tags: texts(record.tags),
        hierarchical_tags: texts(record.hierarchical_tags),
        persons: texts(record.persons),
        faces: record.faces.into_iter().map(region_dto).collect(),
        tag_origins: record
            .tag_origins
            .into_iter()
            .map(|origin| PhotoTagOriginDto {
                tag: origin.tag,
                method: method_dto(origin.method),
                score: origin.score,
            })
            .collect(),
        description_origin: record
            .description_origin
            .map(|origin| PhotoDescriptionOriginDto {
                method: method_dto(origin.method),
                from: origin.from.map(Into::into),
            }),
    }
}

const fn method_dto(method: GenerationMethod) -> PhotoGenerationMethodDto {
    match method {
        GenerationMethod::Model => PhotoGenerationMethodDto::Model,
        GenerationMethod::ZeroShot => PhotoGenerationMethodDto::ZeroShot,
        GenerationMethod::Reused => PhotoGenerationMethodDto::Reused,
    }
}
