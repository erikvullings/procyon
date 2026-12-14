//! Application coverage for the semantic indexing policy (task 0417): what follows consent and
//! model changes is decided by the service, not by each host adapter.

#![allow(clippy::unwrap_used, missing_docs)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fm_application::semantic::{
    DocumentIngestion, FakeSemanticCapability, SemanticCapability, SemanticError, SemanticHealth,
    SemanticIngestionJob, SemanticJobId, SemanticOperationId, SemanticProgressEvent, SemanticQuery,
    SemanticScope, SemanticSearchResult,
};
use fm_application::semantic_components::FakeSemanticComponentCapability;
use fm_application::semantic_library::{
    FixedSemanticEnrolmentEstimator, SemanticAccessContext, SemanticEnrolmentEstimate,
    SemanticEstimateCompleteness, SemanticLibraryConfiguration, SemanticLibraryError,
    SemanticLibraryService, SemanticRootIdentity,
};
use fm_application::{FileManagerService, SemanticIndexingPolicy};
use fm_domain::Location;
use fm_semantic_library::{
    DeviceLibraryIdentity, EligibilityReasonCounts, LibraryId, ModelIdentity, ResourceBudgets,
    ResourceProfile, ResourceProfileKind,
};
use fm_transport_dto::{
    AcceptSemanticInstallationOfferRequestDto, ConfirmSemanticEnrolmentRequestDto,
    CreateSemanticInstallationOfferRequestDto, NavigationModeDto,
    PreviewSemanticEnrolmentRequestDto, RuntimeKindDto, SemanticLibraryStatusDto,
    SemanticProfileDto, UpdateSemanticRootWorkspacesRequestDto, WorkspaceCommandDto,
};
use tempfile::TempDir;
use uuid::Uuid;

const HOST: SemanticAccessContext = SemanticAccessContext::Host;
const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Interaction {
    Restarted,
    Ingested,
}

/// Records what the worker is asked to do.
struct RecordingCapability {
    inner: FakeSemanticCapability,
    interactions: Mutex<Vec<Interaction>>,
}

impl RecordingCapability {
    fn new() -> Self {
        Self {
            inner: FakeSemanticCapability::new(),
            interactions: Mutex::new(Vec::new()),
        }
    }

    fn count(&self, wanted: &Interaction) -> usize {
        self.interactions
            .lock()
            .unwrap()
            .iter()
            .filter(|interaction| *interaction == wanted)
            .count()
    }

    fn push(&self, interaction: Interaction) {
        self.interactions.lock().unwrap().push(interaction);
    }
}

#[async_trait]
impl SemanticCapability for RecordingCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.inner.health().await
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        self.push(Interaction::Ingested);
        self.inner.ingest(ingestion).await
    }

    async fn query(
        &self,
        query: SemanticQuery,
    ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
        self.inner.query(query).await
    }

    async fn ingestion_job(
        &self,
        scope: SemanticScope,
        job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError> {
        self.inner.ingestion_job(scope, job_id).await
    }

    async fn events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        self.inner.events(scope).await
    }

    async fn cancel(&self, operation_id: SemanticOperationId) -> Result<bool, SemanticError> {
        self.inner.cancel(operation_id).await
    }

    async fn shutdown(&self, grace: Duration) -> Result<(), SemanticError> {
        self.inner.shutdown(grace).await
    }

    async fn restart(&self, _grace: Duration) -> Result<(), SemanticError> {
        self.push(Interaction::Restarted);
        Ok(())
    }
}

fn library(state: &TempDir) -> SemanticLibraryService {
    SemanticLibraryService::desktop_managed(
        SemanticLibraryConfiguration::new(
            state.path().join("library-config"),
            state.path().join("semantic-data"),
            DeviceLibraryIdentity::new(
                LibraryId::from_uuid(Uuid::from_u128(0x413)),
                ModelIdentity::new("fixture-model", "revision-1", 384, "fixture-space").unwrap(),
            ),
            ResourceProfile {
                kind: ResourceProfileKind::Balanced,
                budgets: ResourceBudgets::default(),
            },
        ),
        Arc::new(FixedSemanticEnrolmentEstimator::new(
            SemanticEnrolmentEstimate {
                completeness: SemanticEstimateCompleteness::Estimated,
                estimated_files: Some(1),
                estimated_source_bytes: Some(64),
                estimated_extracted_bytes: Some(64),
                estimated_vector_bytes: Some(64),
                skipped_reason_counts: EligibilityReasonCounts::default(),
                missing_model_download_bytes: None,
                unavailable_reason: None,
                filesystem_identity: Some(SemanticRootIdentity::new("volume", "root")),
            },
        )),
    )
    .unwrap()
}

struct Fixture {
    service: FileManagerService,
    capability: Arc<RecordingCapability>,
    root: TempDir,
    workspace: Uuid,
    second_workspace: Uuid,
    _state: TempDir,
}

async fn fixture(policy: SemanticIndexingPolicy, with_components: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("orchard.txt"),
        "Semantic apples grow here.",
    )
    .unwrap();
    let state = tempfile::tempdir().unwrap();
    let capability = Arc::new(RecordingCapability::new());
    let mut service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library(&state))
    .with_semantic_capability(Arc::clone(&capability) as Arc<dyn SemanticCapability>)
    .with_semantic_indexing_policy(policy);
    if with_components {
        service = service
            .with_semantic_component_capability(Arc::new(FakeSemanticComponentCapability::new()));
    }
    // Enrolment is only for the folder a workspace is showing.
    let workspace = service.start_workspace(None).await.unwrap();
    let pane = workspace
        .panes
        .iter()
        .find(|pane| pane.id == workspace.active_pane_id)
        .unwrap();
    service
        .apply_workspace_command(WorkspaceCommandDto::NavigateTab {
            workspace_id: workspace.id,
            pane_id: pane.id,
            tab_id: pane.active_tab_id,
            location: Some(location(root.path())),
            navigation_mode: NavigationModeDto::Push,
            expected_revision: workspace.revision,
        })
        .await
        .unwrap();
    let second_workspace = service.create_workspace(None).await.unwrap().id;
    Fixture {
        service,
        capability,
        root,
        workspace: workspace.id,
        second_workspace,
        _state: state,
    }
}

fn location(path: &Path) -> fm_transport_dto::LocationDto {
    Location::from_native_path(path).unwrap().into()
}

impl Fixture {
    async fn enrol(&self) -> SemanticLibraryStatusDto {
        let location = location(self.root.path());
        let preview = self
            .service
            .preview_semantic_enrolment(
                &HOST,
                PreviewSemanticEnrolmentRequestDto {
                    jsonl_mapping: None,
                    workspace_id: self.workspace,
                    location: location.clone(),
                    recursive: true,
                    pdf_images_enabled: false,
                    pdf_image_page_budget: None,
                },
            )
            .await
            .unwrap();
        self.service
            .confirm_semantic_enrolment(
                &HOST,
                ConfirmSemanticEnrolmentRequestDto {
                    confirmation_id: preview.confirmation_id,
                    policy_revision: preview.policy_revision,
                    workspace_id: self.workspace,
                    location,
                },
            )
            .await
            .unwrap()
    }

    async fn wait_for_ingested(&self, count: usize) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.capability.count(&Interaction::Ingested) < count {
            assert!(
                tokio::time::Instant::now() < deadline,
                "expected {count} ingested documents"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Long enough for a wrongly started background reconcile to show up.
    async fn settle() {
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    async fn offer_and_accept(&self) {
        let offer = self
            .service
            .create_semantic_component_installation_offer(
                CreateSemanticInstallationOfferRequestDto {
                    profile: SemanticProfileDto::EmbeddingGemma2,
                },
            )
            .await
            .unwrap();
        self.service
            .accept_semantic_component_installation_offer(
                AcceptSemanticInstallationOfferRequestDto {
                    offer_id: offer.offer_id,
                },
            )
            .await
            .unwrap();
    }
}

fn root_id(status: &SemanticLibraryStatusDto) -> String {
    status.roots[0].id.clone()
}

#[tokio::test]
async fn a_managed_service_indexes_a_newly_included_folder() {
    let fixture = fixture(SemanticIndexingPolicy::managed(None), false).await;
    fixture.enrol().await;
    fixture.wait_for_ingested(1).await;
}

#[tokio::test]
async fn an_unmanaged_service_records_consent_without_indexing() {
    let fixture = fixture(SemanticIndexingPolicy::Unmanaged, false).await;
    let status = fixture.enrol().await;
    assert_eq!(status.roots.len(), 1);
    Fixture::settle().await;
    assert_eq!(fixture.capability.count(&Interaction::Ingested), 0);
}

#[tokio::test]
async fn the_status_tells_clients_whether_this_host_indexes() {
    let managed = fixture(SemanticIndexingPolicy::managed(None), false).await;
    assert!(managed.enrol().await.indexing_managed);
    let unmanaged = fixture(SemanticIndexingPolicy::Unmanaged, false).await;
    assert!(!unmanaged.enrol().await.indexing_managed);
    assert!(
        !unmanaged
            .service
            .semantic_library_status_dto(&HOST)
            .await
            .unwrap()
            .indexing_managed
    );
}

#[tokio::test]
async fn rescanning_a_root_reindexes_it_only_when_managed() {
    let managed = fixture(SemanticIndexingPolicy::managed(None), false).await;
    let status = managed.enrol().await;
    managed.wait_for_ingested(1).await;
    managed
        .service
        .rescan_semantic_root(&HOST, &root_id(&status))
        .await
        .unwrap();
    managed.wait_for_ingested(2).await;

    let unmanaged = fixture(SemanticIndexingPolicy::Unmanaged, false).await;
    let status = unmanaged.enrol().await;
    unmanaged
        .service
        .rescan_semantic_root(&HOST, &root_id(&status))
        .await
        .unwrap();
    Fixture::settle().await;
    assert_eq!(unmanaged.capability.count(&Interaction::Ingested), 0);
}

#[tokio::test]
async fn rescanning_rejects_a_malformed_root_id() {
    let fixture = fixture(SemanticIndexingPolicy::managed(None), false).await;
    let rejected = fixture
        .service
        .rescan_semantic_root(&HOST, "not-a-root")
        .await;
    assert!(matches!(
        rejected,
        Err(SemanticLibraryError::InvalidRequest)
    ));
}

#[tokio::test]
async fn changing_a_roots_workspaces_reindexes_it_when_managed() {
    let fixture = fixture(SemanticIndexingPolicy::managed(None), false).await;
    let status = fixture.enrol().await;
    fixture.wait_for_ingested(1).await;
    // Indexing commits move the revision too, so retry against the current one.
    let mut updated = false;
    for _ in 0..50 {
        let revision = fixture
            .service
            .semantic_library_status(&HOST)
            .await
            .unwrap()
            .revision;
        let result = fixture
            .service
            .update_semantic_root_workspaces(
                &HOST,
                UpdateSemanticRootWorkspacesRequestDto {
                    root_id: root_id(&status),
                    workspace_ids: vec![fixture.workspace, fixture.second_workspace],
                    policy_revision: revision,
                },
            )
            .await;
        match result {
            Ok(_) => {
                updated = true;
                break;
            }
            Err(SemanticLibraryError::StaleRevision { .. }) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error:?}"),
        }
    }
    assert!(updated, "the workspaces were updated");
    fixture.wait_for_ingested(2).await;
}

#[tokio::test]
async fn installing_a_new_model_marks_the_reindex_pending_then_rebuilds_and_clears_it() {
    let marker_directory = tempfile::tempdir().unwrap();
    let marker = marker_directory.path().join("reindex-pending");
    let fixture = fixture(SemanticIndexingPolicy::managed(Some(marker.clone())), true).await;
    fixture.enrol().await;
    fixture.wait_for_ingested(1).await;

    fixture.offer_and_accept().await;

    assert_eq!(
        fixture.capability.count(&Interaction::Restarted),
        1,
        "the previous worker is stopped"
    );
    assert!(
        fixture.capability.count(&Interaction::Ingested) >= 2,
        "the enrolled root is fed to the new model"
    );
    assert!(!marker.exists(), "a finished rebuild clears its marker");
}

#[tokio::test]
async fn an_unmanaged_service_leaves_a_model_change_alone() {
    let fixture = fixture(SemanticIndexingPolicy::Unmanaged, true).await;
    fixture.enrol().await;
    fixture.offer_and_accept().await;
    assert_eq!(fixture.capability.count(&Interaction::Restarted), 0);
    assert_eq!(fixture.capability.count(&Interaction::Ingested), 0);
}

#[tokio::test]
async fn startup_resumes_an_interrupted_reindex_when_a_marker_remains() {
    let marker_directory = tempfile::tempdir().unwrap();
    let marker = marker_directory.path().join("reindex-pending");
    std::fs::write(&marker, "pending\n").unwrap();
    let fixture = fixture(SemanticIndexingPolicy::managed(Some(marker.clone())), true).await;
    fixture.enrol().await;
    fixture.wait_for_ingested(1).await;

    fixture.service.resume_semantic_indexing_on_startup().await;

    assert_eq!(fixture.capability.count(&Interaction::Restarted), 1);
    assert!(!marker.exists());
}

#[tokio::test]
async fn startup_reconciles_every_root_without_a_restart_when_nothing_is_pending() {
    let marker_directory = tempfile::tempdir().unwrap();
    let marker = marker_directory.path().join("reindex-pending");
    let fixture = fixture(SemanticIndexingPolicy::managed(Some(marker)), true).await;
    fixture.enrol().await;
    fixture.wait_for_ingested(1).await;

    fixture.service.resume_semantic_indexing_on_startup().await;

    assert_eq!(fixture.capability.count(&Interaction::Restarted), 0);
}

#[tokio::test]
async fn startup_does_nothing_for_an_unmanaged_service() {
    let fixture = fixture(SemanticIndexingPolicy::Unmanaged, true).await;
    fixture.enrol().await;
    fixture.service.resume_semantic_indexing_on_startup().await;
    assert_eq!(fixture.capability.count(&Interaction::Ingested), 0);
}
