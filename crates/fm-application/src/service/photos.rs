//! The `FileManagerService` capabilities for photo annotation (task 0425).
//!
//! The behaviour lives in [`crate::photos`]; these methods resolve the lazily composed capability
//! and delegate.

use std::sync::Arc;

use fm_knowledge::semantic_library::SemanticAccessContext;
use fm_transport_dto::{
    PhotoEstimateDto, PhotoExclusionResponseDto, PhotoFailuresPageDto, PhotoJobProgressDto,
    PhotoLocationRequestDto, PhotoRecordResponseDto, PhotoRootRequestDto, PhotoSearchRequestDto,
    PhotoSearchResponseDto, StartPhotoJobResponseDto,
};

use super::*;
use crate::photos::capability::{PhotoCapability, PhotoCapabilityKey};
use crate::photos::follow::{PhotoIndexFollower, resolve_data_root};
use crate::photos::host::photos_unavailable;
use crate::photos::tags::LiveTagSettings;

impl FileManagerService {
    /// Uses `root` as the semantic-data root of the photo index instead of the one the managed
    /// components report (tests and hosts that provision their own).
    #[must_use]
    pub fn with_photo_data_root(mut self, root: std::path::PathBuf) -> Self {
        self.photo_data_root = Some(root);
        self.register_photo_follower();
        self
    }

    pub(super) async fn photo_data_root(&self) -> Option<std::path::PathBuf> {
        resolve_data_root(self.photo_data_root.as_deref(), &self.semantic_components).await
    }

    /// Lets the photo index follow completed operations (task 0432). Registered again whenever
    /// what it depends on is replaced, so it always sees the current components and root.
    pub(super) fn register_photo_follower(&self) {
        self.file_changes.register(
            "photo-index",
            Arc::new(PhotoIndexFollower::new(
                Arc::clone(&self.photos),
                Arc::clone(&self.semantic_components),
                self.photo_data_root.clone(),
            )),
        );
    }

    /// Makes sure an existing photo index hears about folder exclusions: its derived data must
    /// go with the consent. Does nothing (and creates nothing) when there is no photo index yet.
    pub(super) async fn ensure_photo_cleanup(&self) {
        let Some(root) = self.photo_data_root().await else {
            return;
        };
        if root
            .join(crate::photos::store::PHOTO_INDEX_DIRECTORY)
            .exists()
        {
            let _ = self.photo_capability().await;
        }
    }

    /// Resolves the photo capability of the active semantic library; nothing is opened, started
    /// or connected until a photo operation asks for it.
    pub(super) async fn photo_capability(&self) -> Result<Arc<PhotoCapability>, ApplicationError> {
        let library = self.semantic_library().await;
        let status = library
            .status(&SemanticAccessContext::Host)
            .map_err(|_| photos_unavailable())?;
        let identity = status
            .library
            .filter(|_| status.available)
            .ok_or_else(photos_unavailable)?;
        let data_root = self
            .photo_data_root()
            .await
            .ok_or_else(photos_unavailable)?;
        let key = PhotoCapabilityKey {
            data_root,
            library_id: identity.library_id,
        };
        self.photos
            .resolve(key.clone(), &library, || {
                PhotoCapability::build(
                    key,
                    self.model_files.clone(),
                    self.semantic.clone(),
                    Arc::clone(&library),
                    self.llm_profiles.clone(),
                    Arc::new(LiveTagSettings(Arc::clone(&self.settings))),
                )
            })
            .await
            .map_err(|error| {
                tracing::warn!(%error, "could not open the photo index");
                ApplicationError::Internal
            })
    }

    /// Starts a photo annotation job over a consented folder.
    pub async fn start_photo_job(
        &self,
        request: PhotoRootRequestDto,
    ) -> Result<StartPhotoJobResponseDto, ApplicationError> {
        self.photo_capability().await?.start_job(request)
    }

    /// What a photo job over a folder would take, before it is confirmed.
    pub async fn estimate_photo_job(
        &self,
        request: PhotoRootRequestDto,
    ) -> Result<PhotoEstimateDto, ApplicationError> {
        self.photo_capability().await?.estimate(request).await
    }

    /// Progress of a photo job.
    pub async fn photo_job_progress(
        &self,
        job_id: Uuid,
    ) -> Result<PhotoJobProgressDto, ApplicationError> {
        self.photo_capability().await?.progress(job_id)
    }

    /// A page of the failures of a photo job.
    pub async fn photo_job_failures(
        &self,
        job_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<PhotoFailuresPageDto, ApplicationError> {
        self.photo_capability()
            .await?
            .failures(job_id, offset, limit)
    }

    /// Stops a photo job; finished work stays and a new job resumes.
    pub async fn cancel_photo_job(&self, job_id: Uuid) -> Result<(), ApplicationError> {
        self.photo_capability().await?.cancel(job_id)
    }

    /// What the photo index holds for one photo.
    pub async fn photo_record(
        &self,
        request: PhotoLocationRequestDto,
    ) -> Result<PhotoRecordResponseDto, ApplicationError> {
        self.photo_capability().await?.record(request)
    }

    /// Tags, caption and capture time of many photos in one call, from the index only.
    pub async fn photo_briefs(
        &self,
        request: fm_transport_dto::PhotoBriefsRequestDto,
    ) -> Result<fm_transport_dto::PhotoBriefsResponseDto, ApplicationError> {
        self.photo_capability().await?.briefs(request)
    }

    /// Groups photos by what they show, their tags and their capture time, with a 2D map.
    pub async fn photo_clusters(
        &self,
        request: fm_transport_dto::PhotoClustersRequestDto,
    ) -> Result<fm_transport_dto::PhotoClustersResponseDto, ApplicationError> {
        self.photo_capability().await?.clusters(request).await
    }

    /// A page of photos by where they came from (camera, screenshot, messaging, ...), newest
    /// first, with the count and total size of everything that matched (task 0431).
    pub async fn photos_by_source(
        &self,
        request: fm_transport_dto::PhotoSourceQueryRequestDto,
    ) -> Result<fm_transport_dto::PhotoSourcePageDto, ApplicationError> {
        self.photo_capability().await?.source_page(request)
    }

    /// Every photo a source filter matches (bounded), for "select all in this folder".
    pub async fn select_photos_by_source(
        &self,
        request: fm_transport_dto::PhotoSourceSelectionRequestDto,
    ) -> Result<fm_transport_dto::PhotoSourceSelectionDto, ApplicationError> {
        self.photo_capability().await?.source_selection(request)
    }

    /// Marks photos "this is mine" (a false positive of their source), or takes the mark off.
    pub async fn mark_photos_mine(
        &self,
        request: fm_transport_dto::PhotoSourceMarkRequestDto,
    ) -> Result<fm_transport_dto::PhotoSourceMarkResponseDto, ApplicationError> {
        self.photo_capability().await?.mark_mine(request)
    }

    /// Takes reused captions off photos so the next job with captions makes real ones.
    pub async fn reset_reused_photo_captions(
        &self,
        request: fm_transport_dto::PhotoCaptionResetRequestDto,
    ) -> Result<fm_transport_dto::PhotoCaptionResetResponseDto, ApplicationError> {
        self.photo_capability()
            .await?
            .reset_reused_captions(request)
    }

    /// Previews what writing the index's annotations back would add to which files (task 0428).
    pub async fn preview_photo_write_back(
        &self,
        request: fm_transport_dto::PhotoWriteBackRequestDto,
    ) -> Result<fm_transport_dto::PhotoWriteBackPreviewDto, ApplicationError> {
        self.photo_capability()
            .await?
            .write_back_preview(request)
            .await
    }

    /// Starts the write-back of the selected photos as a normal operation (task 0428): progress,
    /// cancellation and undo use the operations API. Photos with nothing to write or a refusal
    /// are returned in `left_out`.
    pub async fn start_photo_write_back(
        &self,
        request: fm_transport_dto::PhotoWriteBackRequestDto,
        idempotency_key: Option<String>,
    ) -> Result<fm_transport_dto::StartPhotoWriteBackResponseDto, ApplicationError> {
        let (operation, left_out) = self
            .photo_capability()
            .await?
            .write_back_request(request)
            .await?;
        let operation = match operation {
            Some(request) => Some(self.start_operation(request, idempotency_key)?),
            None => None,
        };
        Ok(fm_transport_dto::StartPhotoWriteBackResponseDto {
            operation,
            left_out,
        })
    }

    /// Sidecars below a folder whose photo is gone. Listed, never deleted: the person confirms a
    /// normal delete job.
    pub async fn photo_orphans(
        &self,
        request: fm_transport_dto::PhotoOrphansRequestDto,
    ) -> Result<fm_transport_dto::PhotoOrphansPageDto, ApplicationError> {
        self.photo_capability().await?.orphans(request)
    }

    /// Forgets the photo data of a folder (annotations and vectors).
    pub async fn exclude_photo_folder(
        &self,
        request: PhotoLocationRequestDto,
    ) -> Result<PhotoExclusionResponseDto, ApplicationError> {
        self.photo_capability().await?.exclude_folder(request).await
    }

    /// Finds photos by what they show, with a text query.
    pub async fn search_photos(
        &self,
        request: PhotoSearchRequestDto,
    ) -> Result<PhotoSearchResponseDto, ApplicationError> {
        self.photo_capability().await?.search(request).await
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::Duration;

    use fm_domain::WorkspaceId;
    use fm_knowledge::semantic::{
        FakePhotoLabeler, FakeSemanticCapability, LibraryId, SemanticCapability, SemanticScope,
        TenantId,
    };
    use fm_knowledge::semantic_library::{SemanticFolderContext, SemanticLibraryService};
    use fm_transport_dto::{
        LocationDto, PhotoClustersRequestDto, PhotoJobStatusDto, PhotoUnavailableReasonDto,
        RuntimeKindDto,
    };

    use super::*;
    use crate::rejection::reason;

    fn local_dto(path: &std::path::Path) -> LocationDto {
        Location::from_native_path(path).expect("location").into()
    }

    fn solid_jpeg(colour: [u8; 3]) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 48, image::Rgb(colour)))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
        bytes
    }

    fn colour_labeler() -> FakePhotoLabeler {
        Arc::new(|bytes: &[u8]| {
            let pixel = image::load_from_memory(bytes)
                .map(|decoded| *decoded.to_rgb8().get_pixel(0, 0))
                .unwrap_or(image::Rgb([0, 0, 0]));
            let [r, g, b] = pixel.0;
            if r > g && r > b {
                "red"
            } else if g > b {
                "green"
            } else {
                "blue"
            }
            .to_owned()
        })
    }

    struct Setup {
        _dir: tempfile::TempDir,
        album: std::path::PathBuf,
        data: std::path::PathBuf,
        fake: Arc<FakeSemanticCapability>,
        service: FileManagerService,
    }

    fn setup(gemma: bool, library: SemanticLibraryService) -> Setup {
        let dir = tempfile::tempdir().expect("temp dir");
        let album = dir.path().join("album");
        std::fs::create_dir_all(&album).expect("album");
        std::fs::write(album.join("red.jpg"), solid_jpeg([250, 10, 10])).expect("photo");
        std::fs::write(album.join("blue.jpg"), solid_jpeg([10, 10, 250])).expect("photo");
        let mut fake = FakeSemanticCapability::new();
        if gemma {
            fake = fake.with_photo_vectors(colour_labeler());
        }
        let fake = Arc::new(fake);
        let data = dir.path().join("semantic-data");
        let service = FileManagerService::new(
            RuntimeKindDto::Tauri,
            dir.path().join("workspaces"),
            dir.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(Arc::clone(&fake) as Arc<dyn SemanticCapability>)
        .with_photo_data_root(data.clone());
        Setup {
            _dir: dir,
            album,
            data,
            fake,
            service,
        }
    }

    fn enrol(library: &Arc<SemanticLibraryService>, folder: &std::path::Path) -> u64 {
        let context = SemanticFolderContext::new(
            WorkspaceId::from(uuid::Uuid::from_u128(0x425)),
            Location::from_native_path(folder).expect("location"),
        );
        let preview = library
            .preview_enrolment(&SemanticAccessContext::Host, context.clone(), true)
            .expect("preview");
        library
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                &context,
            )
            .expect("enrol")
            .revision
    }

    async fn finish(service: &FileManagerService, job_id: Uuid) -> PhotoJobProgressDto {
        for _ in 0..500 {
            let progress = service.photo_job_progress(job_id).await.expect("progress");
            if progress.status != PhotoJobStatusDto::Running {
                return progress;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the photo job did not finish");
    }

    fn rejection_reason(error: &ApplicationError) -> Option<&str> {
        match error {
            ApplicationError::Rejected(rejection) => Some(rejection.reason.as_str()),
            _ => None,
        }
    }

    #[tokio::test]
    async fn construction_is_lazy_and_never_touches_the_worker_or_the_index() {
        let library = SemanticLibraryService::deterministic_mock();
        let setup = setup(true, library);

        assert!(!setup.data.exists(), "no index is created by construction");
        assert_eq!(setup.fake.photo_embed_calls(), 0);
    }

    #[tokio::test]
    async fn a_job_over_an_enrolled_folder_embeds_indexes_and_is_searchable_until_excluded() {
        let library = SemanticLibraryService::deterministic_mock();
        let setup = setup(true, library);
        let revision = enrol(&setup.service.semantic_library().await, &setup.album);
        let request = PhotoRootRequestDto {
            root: local_dto(&setup.album),
            captions: false,
        };

        let estimate = setup
            .service
            .estimate_photo_job(request.clone())
            .await
            .expect("estimate");
        assert_eq!((estimate.photos, estimate.pending), (2, 2));
        let started = setup.service.start_photo_job(request).await.expect("start");
        let progress = finish(&setup.service, started.job_id).await;

        assert_eq!(progress.status, PhotoJobStatusDto::Completed);
        assert_eq!((progress.discovered, progress.failed), (2, 0));
        assert!(progress.unavailable_stages.is_empty());
        assert!(
            progress
                .stage_timings
                .iter()
                .any(|timing| timing.stage == "image-embedding" && timing.runs == 2),
            "measured at runtime: {progress:?}"
        );
        let failures = setup
            .service
            .photo_job_failures(started.job_id, 0, 10)
            .await
            .expect("failures");
        assert_eq!(failures.total, 0);
        let red = PhotoLocationRequestDto {
            location: local_dto(&setup.album.join("red.jpg")),
        };
        assert!(
            setup
                .service
                .photo_record(red.clone())
                .await
                .expect("record")
                .record
                .is_some()
        );
        let found = setup
            .service
            .search_photos(PhotoSearchRequestDto {
                query: "red".to_owned(),
                limit: Some(1),
            })
            .await
            .expect("search");
        assert_eq!(found.hits[0].location, red.location);

        // Both photos are grouped and mapped; a photo that is not indexed is skipped, not an error.
        let missing = local_dto(&setup.album.join("missing.jpg"));
        let grouped = setup
            .service
            .photo_clusters(PhotoClustersRequestDto {
                locations: vec![
                    red.location.clone(),
                    local_dto(&setup.album.join("blue.jpg")),
                    missing,
                ],
                min_clusters: 1,
                max_clusters: 4,
                image_weight: 1.0,
                tag_weight: 0.5,
                time_weight: 0.5,
                location_weight: 0.5,
            })
            .await
            .expect("clusters");
        assert_eq!(grouped.points.len(), 2, "{grouped:?}");
        assert_eq!(grouped.skipped, 1);
        assert_eq!(
            grouped
                .clusters
                .iter()
                .map(|cluster| cluster.size)
                .sum::<u32>(),
            2
        );
        assert!(
            grouped
                .points
                .iter()
                .all(|point| (point.cluster as usize) < grouped.clusters.len())
        );

        // The semantic library confirms an exclusion: the observer registered by the capability
        // removes the folder's annotations and vectors.
        let library = setup.service.semantic_library().await;
        let context = SemanticFolderContext::new(
            WorkspaceId::from(uuid::Uuid::from_u128(0x425)),
            Location::from_native_path(&setup.album).expect("location"),
        );
        let plan = library
            .plan_exclusion(&SemanticAccessContext::Host, context.clone(), revision)
            .expect("plan");
        library
            .confirm_exclusion(
                &SemanticAccessContext::Host,
                &plan.confirmation_id,
                plan.policy_revision,
                &context,
            )
            .expect("exclude");

        assert!(
            setup
                .service
                .photo_record(red)
                .await
                .expect("record")
                .record
                .is_none()
        );
        for _ in 0..200 {
            if setup
                .fake
                .stored_photo_ids(&SemanticScope::new(
                    TenantId::new("device-local"),
                    LibraryId::new(
                        library
                            .status(&SemanticAccessContext::Host)
                            .expect("status")
                            .library
                            .expect("library")
                            .library_id,
                    ),
                ))
                .is_empty()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the vectors of the excluded folder were not deleted");
    }

    #[tokio::test]
    async fn opening_or_finding_a_photo_marks_interest_and_tags_show_method_and_score() {
        let setup = setup(true, SemanticLibraryService::deterministic_mock());
        enrol(&setup.service.semantic_library().await, &setup.album);
        // The fake's embedding space knows the word "red"; a label of the person's uses it.
        setup
            .service
            .settings
            .lock()
            .expect("settings")
            .photo_tags
            .labels
            .push(fm_settings::PhotoLabelSetting {
                text: "red".to_owned(),
                group: fm_settings::PhotoLabelGroup::Object,
            });
        let started = setup
            .service
            .start_photo_job(PhotoRootRequestDto {
                root: local_dto(&setup.album),
                captions: false,
            })
            .await
            .expect("start");
        finish(&setup.service, started.job_id).await;
        let red = local_dto(&setup.album.join("red.jpg"));
        let blue = local_dto(&setup.album.join("blue.jpg"));
        let capability = setup.service.photo_capability().await.expect("capability");
        let (red_location, blue_location): (Location, Location) =
            (red.clone().into(), blue.clone().into());
        assert!(
            !capability
                .store
                .has_interest(&red_location)
                .expect("interest")
        );

        let record = setup
            .service
            .photo_record(PhotoLocationRequestDto {
                location: red.clone(),
            })
            .await
            .expect("record")
            .record
            .expect("indexed");
        setup
            .service
            .search_photos(PhotoSearchRequestDto {
                query: "blue".to_owned(),
                limit: Some(1),
            })
            .await
            .expect("search");

        assert!(
            capability
                .store
                .has_interest(&red_location)
                .expect("opened")
        );
        assert!(
            capability
                .store
                .has_interest(&blue_location)
                .expect("found")
        );
        assert!(record.tags.iter().any(|tag| tag.value == "red"));
        let origin = record
            .tag_origins
            .iter()
            .find(|origin| origin.tag == "red")
            .expect("the red tag has an origin");
        assert_eq!(
            origin.method,
            fm_transport_dto::PhotoGenerationMethodDto::ZeroShot
        );
        assert!(origin.score.is_some_and(|score| score > 0.9));
        let reset = setup
            .service
            .reset_reused_photo_captions(fm_transport_dto::PhotoCaptionResetRequestDto {
                locations: vec![red],
            })
            .await
            .expect("reset");
        assert_eq!(reset.reset, 0, "nothing was reused");
    }

    #[tokio::test]
    async fn a_folder_the_library_does_not_consent_to_is_refused() {
        let setup = setup(true, SemanticLibraryService::deterministic_mock());

        let error = setup
            .service
            .start_photo_job(PhotoRootRequestDto {
                root: local_dto(&setup.album),
                captions: false,
            })
            .await
            .expect_err("not enrolled");

        assert!(matches!(error, ApplicationError::PermissionDenied));
    }

    #[tokio::test]
    async fn an_e5_library_reports_the_missing_stage_by_code_and_search_as_a_typed_rejection() {
        let setup = setup(false, SemanticLibraryService::deterministic_mock());
        enrol(&setup.service.semantic_library().await, &setup.album);

        let started = setup
            .service
            .start_photo_job(PhotoRootRequestDto {
                root: local_dto(&setup.album),
                captions: false,
            })
            .await
            .expect("start");
        let progress = finish(&setup.service, started.job_id).await;

        assert_eq!(progress.failed, 0);
        // The embedding stage and the zero-shot tag stage need the same Gemma library.
        assert_eq!(progress.unavailable_stages.len(), 2);
        assert!(
            progress
                .unavailable_stages
                .iter()
                .all(|stage| { stage.reason == PhotoUnavailableReasonDto::NeedsGemmaImageLibrary })
        );
        let error = setup
            .service
            .search_photos(PhotoSearchRequestDto {
                query: "red".to_owned(),
                limit: None,
            })
            .await
            .expect_err("unavailable");
        assert_eq!(
            rejection_reason(&error),
            Some(reason::PHOTO_SEARCH_UNAVAILABLE)
        );
    }

    #[tokio::test]
    async fn an_e5_library_finds_photos_by_the_meaning_of_their_caption_and_by_its_words() {
        let setup = setup(false, SemanticLibraryService::deterministic_mock());
        enrol(&setup.service.semantic_library().await, &setup.album);
        std::fs::write(
            setup.album.join("red.jpg.xmp"),
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:description><rdf:Alt><rdf:li xml:lang="x-default">Dogs on the beach</rdf:li></rdf:Alt></dc:description>
 </rdf:Description></rdf:RDF></x:xmpmeta>"#,
        )
        .expect("sidecar");
        let started = setup
            .service
            .start_photo_job(PhotoRootRequestDto {
                root: local_dto(&setup.album),
                captions: false,
            })
            .await
            .expect("start");
        finish(&setup.service, started.job_id).await;

        // "dog beach" is no substring of the caption in that order, but the meaning matches.
        let found = setup
            .service
            .search_photos(PhotoSearchRequestDto {
                query: "beach dog".to_owned(),
                limit: Some(1),
            })
            .await
            .expect("search works on E5 through the caption");

        assert_eq!(
            found.hits[0].location,
            local_dto(&setup.album.join("red.jpg"))
        );
    }

    #[tokio::test]
    async fn without_a_semantic_library_every_photo_operation_is_a_typed_rejection() {
        let setup = setup(true, SemanticLibraryService::unavailable());

        let error = setup
            .service
            .start_photo_job(PhotoRootRequestDto {
                root: local_dto(&setup.album),
                captions: false,
            })
            .await
            .expect_err("no library");

        assert_eq!(rejection_reason(&error), Some(reason::PHOTOS_UNAVAILABLE));
        assert!(!setup.data.exists());
    }
}
