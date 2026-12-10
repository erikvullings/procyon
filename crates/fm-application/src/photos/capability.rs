//! Composition of the photo capability from the semantic library (task 0425).
//!
//! Everything here is lazy: nothing is opened, started or connected until a photo operation is
//! asked for, and the semantic worker is only reached when a job embeds an image or a search
//! runs. The capability is keyed on the semantic-data root and the library id, so moving the
//! data root or switching the embedding library builds a new one, while the running jobs of the
//! current one survive between calls.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use fm_domain::{Location, WorkspaceId};
use fm_knowledge::llm_gateway::KnowledgeLlm;
use fm_knowledge::semantic::{LibraryId, SemanticScope, SemanticService, TenantId};
use fm_knowledge::semantic_library::{
    SemanticAccessContext, SemanticExclusionObserver, SemanticFolderConsent, SemanticFolderContext,
    SemanticLibraryService,
};
use fm_semantic_components::{FacesComponent, SemanticDataRoot};
use fm_vfs::ProviderRegistry;

use crate::agent::llm_profiles::LlmProfileService;

use super::caption::{CaptionStage, LlmCaptionModel, VisionProfileSource};
use super::faces::{FaceStage, FacesGate, PhotoFaceBackend, PhotoFaceService, SemanticFaceBackend};
use super::job::{PhotoAnnotationService, PhotoConsent, PhotoJobConfig};
use super::source::{SourceStage, VectorContentSignals};
use super::stage::AnnotationStage;
use super::store::{PHOTO_INDEX_DIRECTORY, PhotoAnnotationStore, PhotoStoreError};
use super::tags::{CaptionReuseStage, PhotoTagSettingsSource, TagStage};
use super::vectors::{
    ImageEmbeddingStage, PhotoExclusionCleanup, PhotoVectorBackend, PhotoVectorService,
    SemanticPhotoVectors,
};

/// Tenant of photo vectors: photos belong to the device, not to a workspace.
const PHOTO_TENANT: &str = "device-local";
/// Photos processed at the same time by a job.
const JOB_CONCURRENCY: usize = 4;
/// Model calls in flight at the same time: local vision models answer one request at a time.
const CAPTION_CALLS: usize = 1;

/// Consent read from the semantic library as it is *now* (enrolled roots, minus exclusions), so
/// an enrolment or exclusion made while a job runs takes effect for the next folder.
pub(crate) struct LiveConsent {
    library: RwLock<Arc<SemanticLibraryService>>,
}

impl LiveConsent {
    fn new(library: Arc<SemanticLibraryService>) -> Self {
        Self {
            library: RwLock::new(library),
        }
    }

    fn set_library(&self, library: Arc<SemanticLibraryService>) {
        *self.library.write().unwrap_or_else(PoisonError::into_inner) = library;
    }
}

impl PhotoConsent for LiveConsent {
    fn allows(&self, folder: &Location) -> bool {
        let library = Arc::clone(&self.library.read().unwrap_or_else(PoisonError::into_inner));
        // The workspace only matters for `workspace_referenced`, which consent ignores.
        let context = SemanticFolderContext::new(WorkspaceId::new(), folder.clone());
        library
            .folder_status(&SemanticAccessContext::Host, &context)
            .is_ok_and(|status| {
                matches!(
                    status.consent,
                    SemanticFolderConsent::IncludedHere
                        | SemanticFolderConsent::InheritedFromParent
                )
            })
    }
}

/// What a photo operation needs, built once per (data root, library).
pub(crate) struct PhotoCapability {
    pub(crate) store: Arc<PhotoAnnotationStore>,
    pub(crate) annotations: PhotoAnnotationService,
    pub(crate) vectors: Arc<PhotoVectorService>,
    pub(crate) faces: Arc<PhotoFaceService>,
    pub(crate) providers: Arc<ProviderRegistry>,
    pub(crate) consent: Arc<LiveConsent>,
    observer: Arc<dyn SemanticExclusionObserver>,
    pub(crate) key: PhotoCapabilityKey,
}

/// What a capability was built for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhotoCapabilityKey {
    pub(crate) data_root: PathBuf,
    pub(crate) library_id: String,
}

impl PhotoCapability {
    /// Builds the capability over the index below `key.data_root`.
    pub(crate) fn build(
        key: PhotoCapabilityKey,
        providers: ProviderRegistry,
        semantic: SemanticService,
        library: Arc<SemanticLibraryService>,
        llm: LlmProfileService,
        tag_settings: Arc<dyn PhotoTagSettingsSource>,
    ) -> Result<Self, PhotoStoreError> {
        let store = Arc::new(PhotoAnnotationStore::open(&key.data_root)?);
        let consent = Arc::new(LiveConsent::new(library));
        let scope = SemanticScope::new(
            TenantId::new(PHOTO_TENANT),
            LibraryId::new(key.library_id.clone()),
        );
        let face_backend: Arc<dyn PhotoFaceBackend> =
            Arc::new(SemanticFaceBackend::new(semantic.clone(), scope.clone()));
        let backend: Arc<dyn PhotoVectorBackend> =
            Arc::new(SemanticPhotoVectors::new(semantic, scope));
        let providers = Arc::new(providers);
        let write_back_providers = Arc::clone(&providers);
        let faces = Arc::new(PhotoFaceService::new(
            Arc::clone(&store),
            Arc::clone(&face_backend),
            Arc::clone(&consent) as Arc<dyn PhotoConsent>,
            Arc::clone(&providers),
            temp_directory(&key.data_root),
        ));
        let vectors = Arc::new(
            PhotoVectorService::new(
                Arc::clone(&store),
                Arc::clone(&backend),
                Arc::clone(&consent) as Arc<dyn PhotoConsent>,
            )
            .with_faces(Arc::clone(&faces)),
        );
        let gate: Arc<dyn FacesGate> = Arc::new(InstalledFacesGate(FacesComponent::new(
            &SemanticDataRoot::new(key.data_root.clone()),
        )));
        let caption_model = LlmCaptionModel::new(
            Arc::new(llm.clone()) as Arc<dyn KnowledgeLlm>,
            Arc::new(llm) as Arc<dyn VisionProfileSource>,
            CAPTION_CALLS,
        );
        // Order matters: tags need the vector the embedding stage stored; of the deferred stages
        // the reuse stage runs first, so a photo that can borrow a caption never reaches the model.
        let stages: Vec<Arc<dyn AnnotationStage>> = vec![
            Arc::new(ImageEmbeddingStage::new(
                Arc::clone(&store),
                Arc::clone(&backend),
            )),
            Arc::new(FaceStage::new(
                Arc::clone(&store),
                face_backend,
                gate,
                Arc::clone(&faces),
            )),
            Arc::new(SourceStage::new(Arc::clone(&store)).with_content(Arc::new(
                VectorContentSignals::new(Arc::clone(&vectors), Arc::clone(&tag_settings)),
            ))),
            Arc::new(TagStage::new(
                Arc::clone(&store),
                Arc::clone(&backend),
                Arc::clone(&tag_settings),
            )),
            Arc::new(CaptionReuseStage::new(
                Arc::clone(&store),
                backend,
                tag_settings,
            )),
            Arc::new(CaptionStage::new(Arc::new(caption_model))),
        ];
        let annotations = PhotoAnnotationService::new(
            providers,
            Arc::clone(&store),
            Arc::clone(&consent) as Arc<dyn PhotoConsent>,
            stages,
            PhotoJobConfig {
                concurrency: JOB_CONCURRENCY,
                read_embedded_xmp: true,
                deferred_concurrency: 1,
                temp_dir: temp_directory(&key.data_root),
            },
        )
        .with_vectors(Arc::clone(&vectors));
        let observer: Arc<dyn SemanticExclusionObserver> = Arc::new(PhotoExclusionCleanup::new(
            Arc::clone(&store),
            Arc::clone(&vectors),
        ));
        Ok(Self {
            store,
            annotations,
            vectors,
            faces,
            providers: write_back_providers,
            consent,
            observer,
            key,
        })
    }

    /// Points consent at the current library instance and (idempotently) registers the
    /// exclusion cleanup on it. Called on every use, because a desktop library is rebuilt when
    /// components change.
    pub(crate) fn attach(&self, library: &Arc<SemanticLibraryService>) {
        self.consent.set_library(Arc::clone(library));
        library.register_exclusion_observer(Arc::clone(&self.observer));
    }
}

/// Faces are detected only while the component is turned on and its models are installed.
struct InstalledFacesGate(FacesComponent);

impl FacesGate for InstalledFacesGate {
    fn enabled(&self) -> bool {
        self.0.installed_models().ok().flatten().is_some()
    }
}

fn temp_directory(data_root: &Path) -> PathBuf {
    data_root.join(PHOTO_INDEX_DIRECTORY).join("tmp")
}

/// The capability cache of a service.
#[derive(Default)]
pub(crate) struct PhotoComposition {
    current: tokio::sync::Mutex<Option<Arc<PhotoCapability>>>,
}

impl PhotoComposition {
    /// The capability built so far, if any (nothing is built by asking).
    pub(crate) async fn current(&self) -> Option<Arc<PhotoCapability>> {
        self.current.lock().await.clone()
    }

    /// The capability for `key`, built on first use and whenever the key changes.
    pub(crate) async fn resolve(
        &self,
        key: PhotoCapabilityKey,
        library: &Arc<SemanticLibraryService>,
        build: impl FnOnce() -> Result<PhotoCapability, PhotoStoreError>,
    ) -> Result<Arc<PhotoCapability>, PhotoStoreError> {
        let mut current = self.current.lock().await;
        if let Some(existing) = current.as_ref()
            && existing.key == key
        {
            existing.attach(library);
            return Ok(Arc::clone(existing));
        }
        let built = Arc::new(build()?);
        built.attach(library);
        *current = Some(Arc::clone(&built));
        Ok(built)
    }
}
