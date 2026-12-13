//! The host-facing operations of the photo capability: wire types in, wire types out (task 0425).
//!
//! `FileManagerService` only delegates here, so the HTTP and Tauri hosts share one behaviour.

use std::sync::Arc;
use std::time::Duration;

use fm_domain::Location;
use fm_metadata::{FaceRegion, RegionKind};
use fm_transport_dto::{
    PhotoBriefDto, PhotoBriefsRequestDto, PhotoBriefsResponseDto, PhotoCaptionResetRequestDto,
    PhotoCaptionResetResponseDto, PhotoClusterDto, PhotoClusterPointDto, PhotoClustersRequestDto,
    PhotoClustersResponseDto, PhotoDescriptionOriginDto, PhotoEstimateBasisDto, PhotoEstimateDto,
    PhotoExclusionResponseDto, PhotoFailureDto, PhotoFailuresPageDto, PhotoFieldSourceDto,
    PhotoGenerationMethodDto, PhotoGpsDto, PhotoJobProgressDto, PhotoJobStatusDto,
    PhotoLocationRequestDto, PhotoOrphansPageDto, PhotoOrphansRequestDto, PhotoRecordDto,
    PhotoRecordResponseDto, PhotoRegionDto, PhotoRegionKindDto, PhotoRootRequestDto,
    PhotoSearchHitDto, PhotoSearchRequestDto, PhotoSearchResponseDto, PhotoSourceDto,
    PhotoSourceEntryDto, PhotoSourceEvidenceDto, PhotoSourceFilterDto, PhotoSourceMarkRequestDto,
    PhotoSourceMarkResponseDto, PhotoSourcePageDto, PhotoSourceQueryRequestDto,
    PhotoSourceSelectionDto, PhotoSourceSelectionRequestDto, PhotoSourcedTextDto,
    PhotoStageRunsDto, PhotoStageTimingDto, PhotoTagOriginDto, PhotoUnavailableReasonDto,
    PhotoUnavailableStageDto, StartPhotoJobResponseDto,
};
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

/// Photos one [`PhotoCapability::clusters`] call may group (the worker's bound).
const MAX_CLUSTER_PHOTOS: usize = 5_000;
/// K-means iterations per `k` when grouping photos.
const CLUSTER_ITERATIONS: u32 = 50;
/// Seed of the grouping: fixed, so the same photos give the same groups.
const CLUSTER_SEED: u64 = 0x5043;
/// Tags shown per cluster.
const CLUSTER_TOP_TAGS: usize = 3;

/// Photos one [`PhotoCapability::briefs`] call may read.
const MAX_BRIEFS_PER_CALL: usize = 256;

use super::capability::PhotoCapability;
use super::clusters::{ClusterPhoto, ClusterWeights, extra_features};
use super::estimate::{EstimateBasis, PhotoEstimate};
use super::job::{
    PhotoJobOptions, PhotoJobProgress, PhotoJobStatus, StageTiming, UnavailableStage,
};
use super::model::{FieldSource, GenerationMethod, PhotoRecord, Sourced};
use super::source_store::{SourceFilter, SourcedPhoto};
use super::stage::UnavailableReason;
use super::store::vector_id;
use super::vectors::{PhotoClusterSpec, PhotoVectorError, fuse_photo_hits};

/// Entries of a source query page when the request names no limit.
const DEFAULT_SOURCE_PAGE: u32 = 100;
/// Most entries of one source query page.
const MAX_SOURCE_PAGE: u32 = 500;
/// Most photos one selection returns; more is reported as truncated.
const MAX_SOURCE_SELECTION: u64 = 5000;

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

    /// What the index holds for many photos at once: tags, caption and capture time, read from the
    /// index only. Unlike [`Self::record`] it does not count as interest, and it reads no file.
    pub(crate) fn briefs(
        &self,
        request: PhotoBriefsRequestDto,
    ) -> Result<PhotoBriefsResponseDto, ApplicationError> {
        if request.locations.len() > MAX_BRIEFS_PER_CALL {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::SELECTION_SIZE,
                    format!("at most {MAX_BRIEFS_PER_CALL} photos can be read at once"),
                )
                .with("max", MAX_BRIEFS_PER_CALL),
            ));
        }
        let mut briefs = Vec::with_capacity(request.locations.len());
        for location in request.locations {
            let photo: Location = location.clone().into();
            let Some(record) = self.annotations.record(&photo)? else {
                continue;
            };
            briefs.push(PhotoBriefDto {
                location,
                tags: record.tags.into_iter().map(|tag| tag.value).collect(),
                caption: record.description.map(|caption| caption.value),
                taken_at_ms: self.annotations.photo_time(&photo)?,
                gps: self
                    .annotations
                    .photo_place(&photo)?
                    .map(|place| PhotoGpsDto {
                        latitude: place.latitude,
                        longitude: place.longitude,
                    }),
            });
        }
        Ok(PhotoBriefsResponseDto { briefs })
    }

    /// Groups photos by what they show, their tags and their capture time (see
    /// [`super::clusters`]) and places them on a 2D map. Reads the index and the stored image
    /// vectors only; no file is read and it does not count as interest.
    pub(crate) async fn clusters(
        &self,
        request: PhotoClustersRequestDto,
    ) -> Result<PhotoClustersResponseDto, ApplicationError> {
        if request.locations.len() > MAX_CLUSTER_PHOTOS {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::SELECTION_SIZE,
                    format!("at most {MAX_CLUSTER_PHOTOS} photos can be grouped at once"),
                )
                .with("max", MAX_CLUSTER_PHOTOS),
            ));
        }
        let mut locations: Vec<Location> =
            request.locations.into_iter().map(Location::from).collect();
        locations.sort_by(|left, right| left.uri.cmp(&right.uri));
        locations.dedup();
        let requested = locations.len();
        let mut photos = Vec::with_capacity(requested);
        for location in locations {
            let Some(record) = self.annotations.record(&location)? else {
                continue;
            };
            photos.push(ClusterPhoto {
                taken_at_ms: self.annotations.photo_time(&location)?,
                place: self.annotations.photo_place(&location)?,
                tags: record.tags.into_iter().map(|tag| tag.value).collect(),
                location,
            });
        }
        let weights = ClusterWeights::sanitised(
            request.image_weight,
            request.tag_weight,
            request.time_weight,
            request.location_weight,
        );
        let spec = PhotoClusterSpec {
            min_clusters: request.min_clusters.max(1),
            max_clusters: request.max_clusters.max(request.min_clusters).max(1),
            max_iterations: CLUSTER_ITERATIONS,
            seed: CLUSTER_SEED,
            image_weight: weights.image,
            extra_features: extra_features(&photos, weights),
        };
        let ids: Vec<String> = photos
            .iter()
            .map(|photo| vector_id(&photo.location))
            .collect();
        let clusters = match self.vectors.cluster(&ids, &spec).await {
            Ok(clusters) => clusters,
            Err(PhotoVectorError::Unavailable) => return Err(search_unavailable()),
            Err(PhotoVectorError::Cancelled) => return Err(ApplicationError::OperationCancelled),
            Err(PhotoVectorError::Failed(message)) => {
                tracing::warn!(%message, "photo clustering failed");
                return Err(ApplicationError::Internal);
            }
        };
        let by_id: std::collections::HashMap<&str, &ClusterPhoto> =
            ids.iter().map(String::as_str).zip(&photos).collect();
        let mut points = Vec::with_capacity(clusters.assignments.len());
        let mut members: Vec<Vec<&ClusterPhoto>> = vec![Vec::new(); clusters.representatives.len()];
        for ((id, cluster), (x, y)) in clusters.assignments.iter().zip(&clusters.coordinates) {
            let (Some(photo), Some(slot)) =
                (by_id.get(id.as_str()), members.get_mut(*cluster as usize))
            else {
                continue;
            };
            slot.push(photo);
            points.push(PhotoClusterPointDto {
                location: photo.location.clone().into(),
                x: *x,
                y: *y,
                cluster: *cluster,
            });
        }
        let described = clusters
            .representatives
            .iter()
            .zip(&members)
            .enumerate()
            .filter_map(|(index, (representative, cluster_members))| {
                let photo = by_id.get(representative.as_str())?;
                Some(PhotoClusterDto {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    size: u32::try_from(cluster_members.len()).unwrap_or(u32::MAX),
                    representative: photo.location.clone().into(),
                    top_tags: top_tags(cluster_members),
                })
            })
            .collect();
        Ok(PhotoClustersResponseDto {
            clusters: described,
            skipped: u32::try_from(requested.saturating_sub(points.len())).unwrap_or(u32::MAX),
            points,
        })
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
        let mut record = record.map(record_dto);
        if let Some(record) = &mut record {
            record.source = self
                .store
                .source_of(&photo)
                .map_err(|error| {
                    tracing::warn!(%error, "could not read the source of a photo");
                    ApplicationError::Internal
                })?
                .map(source_entry_dto);
        }
        Ok(PhotoRecordResponseDto { record })
    }

    /// A page of photos by where they came from, newest first, with totals.
    pub(crate) fn source_page(
        &self,
        request: PhotoSourceQueryRequestDto,
    ) -> Result<PhotoSourcePageDto, ApplicationError> {
        let limit = u64::from(
            request
                .limit
                .unwrap_or(DEFAULT_SOURCE_PAGE)
                .clamp(1, MAX_SOURCE_PAGE),
        );
        let page = self
            .store
            .query_sources(
                &source_filter(request.filter),
                self.consent.as_ref(),
                request.offset,
                limit,
            )
            .map_err(source_failure)?;
        let shown = u64::try_from(page.photos.len()).unwrap_or(u64::MAX);
        Ok(PhotoSourcePageDto {
            has_more: request.offset.saturating_add(shown) < page.total_count,
            offset: request.offset,
            total_count: page.total_count,
            total_size_bytes: page.total_size_bytes,
            entries: page.photos.into_iter().map(source_entry_dto).collect(),
        })
    }

    /// Every photo a source filter matches (bounded), for selecting them all at once.
    pub(crate) fn source_selection(
        &self,
        request: PhotoSourceSelectionRequestDto,
    ) -> Result<PhotoSourceSelectionDto, ApplicationError> {
        let page = self
            .store
            .query_sources(
                &source_filter(request.filter),
                self.consent.as_ref(),
                0,
                MAX_SOURCE_SELECTION,
            )
            .map_err(source_failure)?;
        let returned = u64::try_from(page.photos.len()).unwrap_or(u64::MAX);
        Ok(PhotoSourceSelectionDto {
            truncated: returned < page.total_count,
            total_count: page.total_count,
            total_size_bytes: page.total_size_bytes,
            locations: page
                .photos
                .into_iter()
                .map(|photo| photo.location.into())
                .collect(),
        })
    }

    /// Marks photos "this is mine", or takes the mark off.
    pub(crate) fn mark_mine(
        &self,
        request: PhotoSourceMarkRequestDto,
    ) -> Result<PhotoSourceMarkResponseDto, ApplicationError> {
        let photos: Vec<Location> = request.locations.into_iter().map(Into::into).collect();
        let changed = if request.mine {
            self.store.mark_mine(&photos)
        } else {
            self.store.unmark_mine(&photos)
        }
        .map_err(source_failure)?;
        Ok(PhotoSourceMarkResponseDto {
            changed: changed as u64,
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
        captions_total: progress.deferred_total,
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

fn source_failure(error: super::store::PhotoStoreError) -> ApplicationError {
    tracing::warn!(%error, "photo source query failed");
    ApplicationError::Internal
}

fn source_filter(dto: PhotoSourceFilterDto) -> SourceFilter {
    SourceFilter {
        sources: dto.sources.into_iter().map(source_of_dto).collect(),
        folder: dto.folder.map(Into::into),
        recursive: dto.recursive,
        from_ms: dto.from_ms,
        to_ms: dto.to_ms,
        include_mine: dto.include_mine,
    }
}

const fn source_of_dto(source: PhotoSourceDto) -> fm_metadata::PhotoSource {
    match source {
        PhotoSourceDto::Camera => fm_metadata::PhotoSource::Camera,
        PhotoSourceDto::Screenshot => fm_metadata::PhotoSource::Screenshot,
        PhotoSourceDto::Messaging => fm_metadata::PhotoSource::Messaging,
        PhotoSourceDto::EditedExported => fm_metadata::PhotoSource::EditedExported,
        PhotoSourceDto::Unknown => fm_metadata::PhotoSource::Unknown,
    }
}

const fn photo_source_dto(source: fm_metadata::PhotoSource) -> PhotoSourceDto {
    match source {
        fm_metadata::PhotoSource::Camera => PhotoSourceDto::Camera,
        fm_metadata::PhotoSource::Screenshot => PhotoSourceDto::Screenshot,
        fm_metadata::PhotoSource::Messaging => PhotoSourceDto::Messaging,
        fm_metadata::PhotoSource::EditedExported => PhotoSourceDto::EditedExported,
        fm_metadata::PhotoSource::Unknown => PhotoSourceDto::Unknown,
    }
}

fn source_entry_dto(photo: SourcedPhoto) -> PhotoSourceEntryDto {
    PhotoSourceEntryDto {
        location: photo.location.into(),
        source: photo_source_dto(photo.source),
        evidence: photo
            .evidence
            .into_iter()
            .map(|evidence| PhotoSourceEvidenceDto {
                rule: evidence.rule,
                strong: evidence.strong,
            })
            .collect(),
        rule_version: photo.rule_version,
        size_bytes: photo.size_bytes,
        time_ms: photo.time_ms,
        mine: photo.mine,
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
        source: None,
    }
}

const fn method_dto(method: GenerationMethod) -> PhotoGenerationMethodDto {
    match method {
        GenerationMethod::Model => PhotoGenerationMethodDto::Model,
        GenerationMethod::ZeroShot => PhotoGenerationMethodDto::ZeroShot,
        GenerationMethod::Reused => PhotoGenerationMethodDto::Reused,
    }
}

/// The most common tags among `members`, most common first (ties alphabetical).
fn top_tags(members: &[&ClusterPhoto]) -> Vec<String> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for photo in members {
        let own: std::collections::BTreeSet<&str> = photo.tags.iter().map(String::as_str).collect();
        for tag in own {
            *counts.entry(tag.to_owned()).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    ranked
        .into_iter()
        .take(CLUSTER_TOP_TAGS)
        .map(|(tag, _)| tag)
        .collect()
}
