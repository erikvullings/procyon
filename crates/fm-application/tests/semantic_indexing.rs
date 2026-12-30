//! Application integration coverage for explicit one-shot semantic indexing.

#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(feature = "gemma-native")]
use std::time::Instant;

use async_trait::async_trait;
use fm_application::FileManagerService;
use fm_application::document_summary::{DocumentSummaryCapability, DocumentSummaryError};
#[cfg(feature = "gemma-native")]
use fm_application::semantic::IpcSemanticCapability;
use fm_application::semantic::{
    DocumentIngestion, FakeSemanticCapability, PdfStreamIngestion, SemanticCapability,
    SemanticError, SemanticHealth, SemanticIngestionJob, SemanticIngestionState, SemanticJobId,
    SemanticOperationId, SemanticProgressEvent, SemanticQuery, SemanticScope, SemanticSearchResult,
};
#[cfg(unix)]
use fm_application::semantic::{LibraryId as WorkerLibraryId, TenantId};
use fm_application::semantic_indexing::SemanticIndexingError;
use fm_application::semantic_library::{
    FixedSemanticEnrolmentEstimator, SemanticAccessContext, SemanticEnrolmentEstimate,
    SemanticEstimateCompleteness, SemanticFolderContext, SemanticLibraryConfiguration,
    SemanticLibraryService, SemanticRootIdentity,
};
use fm_application::semantic_ocr::{
    OcrAvailability, OcrExecutableProbe, OcrPolicyStore, OcrRemediationJob, OcrRemediationOutcome,
    OcrRemediationScope, OcrRemediationState, OcrRemediationTarget, OcrReplacementOutcome,
    OcrReplacementSkip, SemanticOcrError, SemanticOcrService,
};
use fm_domain::{Location, WorkspaceId};
use fm_events::{BackendEventPayload, SessionId, SubscriptionEvent};
use fm_semantic_library::{
    CPU_PDF_IMAGE_PAGE_BUDGET, DeviceLibraryIdentity, EligibilityOverride, EligibilityReason,
    EligibilityReasonCounts, GemmaMediaSelection, LibraryId, ModelIdentity, ResourceBudgets,
    ResourceProfile, ResourceProfileKind, RootId,
};
use fm_semantic_worker::document_summary::{
    GeneratedSummary, PrepareDocumentSummary, PreparedDocumentSummary,
};
#[cfg(feature = "gemma-native")]
use fm_semantic_worker::gemma_native::{GemmaMedia, GemmaNativeFiles};
use fm_semantic_worker::semantic_storage::StoredDocumentSummary;
#[cfg(feature = "gemma-native")]
use fm_semantic_worker::{ManagedWorkerLaunch, ManagedWorkerResolver};
#[cfg(any(unix, feature = "gemma-native"))]
use fm_transport_dto::ResolveRagCitationRequestDto;
use fm_transport_dto::RuntimeKindDto;
#[cfg(all(unix, feature = "gemma-native"))]
use fm_transport_dto::{
    SearchModeDto, SearchQueryDto, SearchScopeDto, SearchSemanticPredicateDto,
    SemanticSearchScopeDto, StartSearchRequestDto,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const HOST: SemanticAccessContext = SemanticAccessContext::Host;

struct MissingRebuildSummary(Arc<AtomicUsize>);

#[async_trait]
impl DocumentSummaryCapability for MissingRebuildSummary {
    async fn prepare(
        &self,
        _request: PrepareDocumentSummary,
        _cancellation: &CancellationToken,
    ) -> Result<PreparedDocumentSummary, DocumentSummaryError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(DocumentSummaryError::NotFound)
    }

    async fn publish(
        &self,
        _prepared: &PreparedDocumentSummary,
        _generated: GeneratedSummary,
        _cancellation: &CancellationToken,
    ) -> Result<StoredDocumentSummary, DocumentSummaryError> {
        Err(DocumentSummaryError::NotFound)
    }

    async fn current(
        &self,
        _request: &PrepareDocumentSummary,
    ) -> Result<Option<(StoredDocumentSummary, bool)>, DocumentSummaryError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(DocumentSummaryError::NotFound)
    }
}

struct FailingDocumentCapability {
    inner: FakeSemanticCapability,
}

struct RemediatingDocumentCapability {
    inner: FakeSemanticCapability,
    ocr_enabled: AtomicBool,
    complete_after_restart: bool,
    restart_count: AtomicUsize,
    health_count: AtomicUsize,
    cancel_count: AtomicUsize,
    remediated_contents: Mutex<Vec<Vec<u8>>>,
    ingested_titles: Mutex<Vec<String>>,
    ingested_pdf_consents: Mutex<Vec<(String, bool)>>,
    /// Simulates the worker retaining OCR output: directory plus output bytes.
    retained_output: Option<(std::path::PathBuf, Vec<u8>)>,
    /// Runs the real OCRmyPDF converter (retention directory, executable).
    real_ocr: Option<(std::path::PathBuf, std::path::PathBuf)>,
}

impl RemediatingDocumentCapability {
    /// Mirrors the semantic worker: the deterministic converter decides
    /// whether OCR is needed and, once enabled, the real OCR converter runs
    /// with output retention.
    fn real_ocr_requires_ocr(&self, content: &[u8], ocr_enabled: bool) -> Option<bool> {
        use fm_semantic_conversion::{
            ConversionContext, ConversionOutcome, DocumentMetadata, SourceContent,
        };

        let (retention, executable) = self.real_ocr.as_ref()?;
        let metadata = DocumentMetadata::unknown().with_media_type("application/pdf");
        // The worker allows OCR four minutes per document.
        let context =
            ConversionContext::new().with_budgets(fm_semantic_conversion::ConversionBudgets {
                timeout: Duration::from_secs(4 * 60),
                ..Default::default()
            });
        let converter = if ocr_enabled {
            fm_semantic_docling::converter_with_optional_ocr(Some(
                fm_semantic_docling::OcrMyPdfConfiguration::new(executable)
                    .with_retention_directory(retention),
            ))
        } else {
            fm_semantic_docling::converter_with_optional_ocr(None)
        };
        let outcome = converter
            .convert(SourceContent::Bytes(content), &metadata, &context)
            .unwrap();
        Some(matches!(outcome, ConversionOutcome::NoTextLayer { .. }))
    }
}

/// Content the fake worker treats as a scan: legacy `scan-` fixtures and
/// real PDFs carrying the marker in an uncompressed content stream.
fn is_scan(content: &[u8]) -> bool {
    content.starts_with(b"scan-") || content.windows(11).any(|window| window == b"scan-marker")
}

impl RemediatingDocumentCapability {
    fn new() -> Self {
        Self {
            inner: FakeSemanticCapability::new(),
            ocr_enabled: AtomicBool::new(false),
            complete_after_restart: true,
            restart_count: AtomicUsize::new(0),
            health_count: AtomicUsize::new(0),
            cancel_count: AtomicUsize::new(0),
            remediated_contents: Mutex::new(Vec::new()),
            ingested_titles: Mutex::new(Vec::new()),
            ingested_pdf_consents: Mutex::new(Vec::new()),
            retained_output: None,
            real_ocr: None,
        }
    }

    #[cfg(target_os = "macos")]
    fn real(retention: std::path::PathBuf, executable: std::path::PathBuf) -> Self {
        Self {
            real_ocr: Some((retention, executable)),
            ..Self::new()
        }
    }

    fn retaining(directory: std::path::PathBuf, output: Vec<u8>) -> Self {
        Self {
            retained_output: Some((directory, output)),
            ..Self::new()
        }
    }

    fn pending() -> Self {
        Self {
            complete_after_restart: false,
            ..Self::new()
        }
    }
}

#[async_trait]
impl SemanticCapability for RemediatingDocumentCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.health_count.fetch_add(1, Ordering::AcqRel);
        self.inner.health().await
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        self.ingested_pdf_consents.lock().unwrap().push((
            ingestion.metadata.get("title").cloned().unwrap_or_default(),
            ingestion.pdf_images_consented,
        ));
        self.ingested_titles.lock().unwrap().push(
            ingestion
                .metadata
                .get("title")
                .expect("host supplies a real display title")
                .clone(),
        );
        let enabled = self.ocr_enabled.load(Ordering::Acquire);
        if let Some(still_textless) = self.real_ocr_requires_ocr(&ingestion.content, enabled) {
            if still_textless && !enabled {
                return Ok(SemanticJobId::new(format!(
                    "ocr-required-{}",
                    ingestion.document_id.as_str()
                )));
            }
            return self.inner.ingest(ingestion).await;
        }
        if is_scan(&ingestion.content) && !self.ocr_enabled.load(Ordering::Acquire) {
            return Ok(SemanticJobId::new(format!(
                "ocr-required-{}",
                ingestion.document_id.as_str()
            )));
        }
        if is_scan(&ingestion.content) {
            if let Some((directory, output)) = &self.retained_output {
                std::fs::write(
                    fm_semantic_docling::retained_ocr_output_path(
                        directory,
                        &fm_semantic_docling::ocr_source_digest(&ingestion.content),
                    ),
                    output,
                )
                .unwrap();
            }
            self.remediated_contents
                .lock()
                .unwrap()
                .push(ingestion.content.clone());
            if !self.complete_after_restart {
                return Ok(SemanticJobId::new(format!(
                    "pending-{}",
                    ingestion.document_id.as_str()
                )));
            }
        }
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
        if job_id.as_str().starts_with("ocr-required-") {
            return Ok(SemanticIngestionJob {
                document_id: fm_application::semantic::DocumentId::new(
                    job_id.as_str().trim_start_matches("ocr-required-"),
                ),
                job_id,
                state: SemanticIngestionState::Skipped,
                completed_units: 0,
                invalid_facet_counts: Default::default(),
                detail: Some(
                    "Add a searchable text layer with OCRmyPDF, then reindex the file.".into(),
                ),
            });
        }
        if job_id.as_str().starts_with("pending-") {
            return Ok(SemanticIngestionJob {
                document_id: fm_application::semantic::DocumentId::new(
                    job_id.as_str().trim_start_matches("pending-"),
                ),
                job_id,
                state: SemanticIngestionState::Running,
                completed_units: 0,
                invalid_facet_counts: Default::default(),
                detail: None,
            });
        }
        self.inner.ingestion_job(scope, job_id).await
    }

    async fn events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        self.inner.events(scope).await
    }

    async fn cancel(&self, operation_id: SemanticOperationId) -> Result<bool, SemanticError> {
        if self.ocr_enabled.load(Ordering::Acquire) {
            self.cancel_count.fetch_add(1, Ordering::AcqRel);
        }
        self.inner.cancel(operation_id).await
    }

    async fn shutdown(&self, grace: Duration) -> Result<(), SemanticError> {
        self.inner.shutdown(grace).await
    }

    async fn restart(&self, _grace: Duration) -> Result<(), SemanticError> {
        self.restart_count.fetch_add(1, Ordering::AcqRel);
        self.ocr_enabled.store(true, Ordering::Release);
        Ok(())
    }
}

struct AvailableOcrProbe;

struct NegotiatedPdfCapability {
    inner: FakeSemanticCapability,
    streamed_bytes: Mutex<Option<u64>>,
}

#[async_trait]
impl SemanticCapability for NegotiatedPdfCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.inner.health().await
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        self.inner.ingest(ingestion).await
    }

    async fn ingest_pdf_stream(
        &self,
        ingestion: PdfStreamIngestion<'_>,
    ) -> Result<SemanticJobId, SemanticError> {
        let PdfStreamIngestion {
            scope,
            operation_id,
            document_id,
            metadata,
            pdf_images_consented,
            content_bytes,
            content_sha256,
            reader,
        } = ingestion;
        let mut digest = Sha256::new();
        let mut total = 0_u64;
        let mut frame = [0_u8; 64 * 1024];
        loop {
            let read = reader
                .read(&mut frame)
                .await
                .map_err(|error| SemanticError::WorkerFailure(error.to_string()))?;
            if read == 0 {
                break;
            }
            total += read as u64;
            digest.update(&frame[..read]);
        }
        if total != content_bytes || <[u8; 32]>::from(digest.finalize()) != content_sha256 {
            return Err(SemanticError::InvalidRequest(
                "streamed PDF source changed".into(),
            ));
        }
        *self.streamed_bytes.lock().unwrap() = Some(total);
        self.inner
            .ingest(DocumentIngestion {
                scope,
                operation_id,
                document_id,
                metadata,
                media_type: "application/pdf".into(),
                pdf_images_consented,
                content: b"bounded synthetic PDF stream".to_vec(),
            })
            .await
    }

    async fn max_pdf_source_bytes(&self) -> Result<u64, SemanticError> {
        Ok(200 * 1024 * 1024)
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
}

impl OcrExecutableProbe for AvailableOcrProbe {
    fn probe(&self) -> OcrAvailability {
        OcrAvailability::Available {
            executable: Path::new("/usr/local/bin/ocrmypdf").to_path_buf(),
            version: "16.10.4".to_owned(),
        }
    }
}

#[async_trait]
impl SemanticCapability for FailingDocumentCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.inner.health().await
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        if ingestion.content == b"conversion fails" {
            return Ok(SemanticJobId::new(format!(
                "failed-{}",
                ingestion.document_id.as_str()
            )));
        }
        if ingestion.content == b"no text layer" {
            return Ok(SemanticJobId::new(format!(
                "skipped-{}",
                ingestion.document_id.as_str()
            )));
        }
        if ingestion.content == b"coverage incomplete" {
            return Ok(SemanticJobId::new(format!(
                "coverage-{}",
                ingestion.document_id.as_str()
            )));
        }
        if ingestion.content == b"facet truncation" {
            return Ok(SemanticJobId::new(format!(
                "facets-{}",
                ingestion.document_id.as_str()
            )));
        }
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
        if job_id.as_str().starts_with("failed-") {
            return Ok(SemanticIngestionJob {
                document_id: fm_application::semantic::DocumentId::new(
                    job_id.as_str().trim_start_matches("failed-"),
                ),
                job_id,
                state: SemanticIngestionState::Failed,
                completed_units: 0,
                invalid_facet_counts: Default::default(),
                detail: Some(
                    "page 33 image 1 exceeds the PDF visual limit; no partial generation published"
                        .into(),
                ),
            });
        }
        if job_id.as_str().starts_with("skipped-") {
            return Ok(SemanticIngestionJob {
                document_id: fm_application::semantic::DocumentId::new(
                    job_id.as_str().trim_start_matches("skipped-"),
                ),
                job_id,
                state: SemanticIngestionState::Skipped,
                completed_units: 0,
                invalid_facet_counts: Default::default(),
                detail: Some(
                    "Add a searchable text layer with OCRmyPDF, then reindex the file.".into(),
                ),
            });
        }
        if job_id.as_str().starts_with("coverage-") {
            return Ok(SemanticIngestionJob {
                document_id: fm_application::semantic::DocumentId::new(
                    job_id.as_str().trim_start_matches("coverage-"),
                ),
                job_id,
                state: SemanticIngestionState::Completed,
                completed_units: 1,
                invalid_facet_counts: BTreeMap::from([("published_at".to_owned(), 2)]),
                detail: Some("page 3 has no searchable image evidence".into()),
            });
        }
        if job_id.as_str().starts_with("facets-") {
            return Ok(SemanticIngestionJob {
                document_id: fm_application::semantic::DocumentId::new(
                    job_id.as_str().trim_start_matches("facets-"),
                ),
                job_id,
                state: SemanticIngestionState::Completed,
                completed_units: 1,
                invalid_facet_counts: (0..=64)
                    .map(|index| (format!("facet-{index:02}"), 1))
                    .collect(),
                detail: None,
            });
        }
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
}

fn project_temp_dir(prefix: &str) -> TempDir {
    let parent = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(parent)
        .unwrap()
}

#[cfg(feature = "gemma-native")]
async fn sample_installed_pdf_processes(
    worker_pid_file: Option<std::path::PathBuf>,
    stop: Arc<AtomicBool>,
) -> (u64, u64) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    let host_pid = Pid::from_u32(std::process::id());
    let mut system = System::new();
    let mut host_peak = 0;
    let mut worker_peak = 0;
    while !stop.load(Ordering::Acquire) {
        let worker_pid = worker_pid_file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|pid| pid.trim().parse::<u32>().ok())
            .map(Pid::from_u32);
        let pids = worker_pid.map_or_else(|| vec![host_pid], |pid| vec![host_pid, pid]);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            false,
            ProcessRefreshKind::nothing().with_memory(),
        );
        if let Some(host) = system.process(host_pid) {
            host_peak = host_peak.max(host.memory());
        }
        if let Some(worker) = worker_pid.and_then(|pid| system.process(pid)) {
            worker_peak = worker_peak.max(worker.memory());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    (host_peak, worker_peak)
}

#[cfg(feature = "gemma-native")]
#[tokio::test]
async fn installed_pdf_resource_sampler_observes_host_and_worker_processes() {
    let runtime = project_temp_dir("gemma-resource-sampler-");
    std::fs::write(
        runtime.path().join("worker.pid"),
        std::process::id().to_string(),
    )
    .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = tokio::spawn(sample_installed_pdf_processes(
        Some(runtime.path().join("worker.pid")),
        Arc::clone(&stop),
    ));
    tokio::time::sleep(Duration::from_millis(500)).await;
    stop.store(true, Ordering::Release);
    let (host, worker) = sampler.await.unwrap();
    assert!(host > 0, "host RSS sampler produced no samples");
    assert_eq!(
        worker, host,
        "synthetic worker PID points at the host process"
    );
    std::fs::remove_file(runtime.path().join("worker.pid")).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = tokio::spawn(sample_installed_pdf_processes(
        Some(runtime.path().join("worker.pid")),
        Arc::clone(&stop),
    ));
    tokio::time::sleep(Duration::from_millis(250)).await;
    stop.store(true, Ordering::Release);
    let (_, missing_worker) = sampler.await.unwrap();
    assert_eq!(
        missing_worker, 0,
        "missing worker PID must not fabricate RSS"
    );
}

fn library(directory: &TempDir) -> SemanticLibraryService {
    library_with_model(
        directory,
        ModelIdentity::new("fixture-model", "revision-1", 384, "fixture-space").unwrap(),
    )
}

fn library_with_model(directory: &TempDir, model: ModelIdentity) -> SemanticLibraryService {
    library_with_budgets(directory, model, ResourceBudgets::default())
}

fn library_with_budgets(
    directory: &TempDir,
    model: ModelIdentity,
    budgets: ResourceBudgets,
) -> SemanticLibraryService {
    SemanticLibraryService::desktop_managed(
        SemanticLibraryConfiguration::new(
            directory.path().join("library-config"),
            directory.path().join("semantic-data"),
            DeviceLibraryIdentity::new(LibraryId::from_uuid(Uuid::from_u128(0x190)), model),
            ResourceProfile {
                kind: ResourceProfileKind::Balanced,
                budgets,
            },
        ),
        Arc::new(FixedSemanticEnrolmentEstimator::new(
            SemanticEnrolmentEstimate {
                completeness: SemanticEstimateCompleteness::Estimated,
                estimated_files: Some(2),
                estimated_source_bytes: Some(128),
                estimated_extracted_bytes: Some(128),
                estimated_vector_bytes: Some(128),
                skipped_reason_counts: EligibilityReasonCounts::default(),
                missing_model_download_bytes: None,
                unavailable_reason: None,
                filesystem_identity: Some(SemanticRootIdentity::new("volume", "root")),
            },
        )),
    )
    .unwrap()
}

#[tokio::test]
async fn unindexed_summary_preview_extracts_on_demand_without_enrolling_the_folder() {
    let source_root = project_temp_dir("summary-source-");
    let source = source_root.path().join("unindexed-summary.txt");
    std::fs::write(&source, "Opening passage for an unenrolled document.").unwrap();
    let state = project_temp_dir("summary-state-");
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library(&state));
    let target = fm_transport_dto::DocumentSummaryTargetDto {
        workspace_id: Uuid::new_v4(),
        entry_id: Uuid::new_v4(),
        location: Location::from_native_path(&source).unwrap().into(),
    };
    let preview = service
        .preview_document_summary(
            &HOST,
            fm_transport_dto::PreviewDocumentSummaryRequestDto {
                target: target.clone(),
                input_token_budget: 4_096,
                profile_id: None,
                include_images: false,
            },
        )
        .await
        .expect("on-demand conversion of an unenrolled source");
    assert_eq!(
        preview.selection_mode,
        fm_transport_dto::DocumentSummarySelectionModeDto::FullDocument
    );
    assert_eq!(preview.key_passages.len(), 1);
    assert!(preview.key_passages[0].content.contains("Opening passage"));
    assert!(preview.source_tokens > 0);
    assert!(
        service
            .get_document_summary(
                &HOST,
                fm_transport_dto::GetDocumentSummaryRequestDto { target },
            )
            .await
            .expect("no persisted summary")
            .is_none()
    );
}

#[tokio::test]
async fn enrolled_summary_preview_remains_available_during_worker_index_rebuild() {
    let source_root = project_temp_dir("rebuilding-summary-source-");
    let source = source_root.path().join("article.txt");
    std::fs::write(&source, "Opening evidence for an enrolled article.").unwrap();
    let state = project_temp_dir("rebuilding-summary-state-");
    let library = library(&state);
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1910));
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(source_root.path()).unwrap(),
    );
    let missing_calls = Arc::new(AtomicUsize::new(0));
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()))
    .with_document_summary_capability(Arc::new(MissingRebuildSummary(Arc::clone(&missing_calls))));
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.ingested_occurrences, 1);
    let snapshot = service
        .list_directory(fm_transport_dto::ListDirectoryRequest {
            workspace_id: workspace_id.into(),
            pane_id: Uuid::new_v4(),
            request_id: Uuid::new_v4(),
            location: Location::from_native_path(source_root.path())
                .unwrap()
                .into(),
            continuation_token: None,
            sort: Vec::new(),
            show_hidden: false,
            folders_first: false,
            show_git_status: false,
        })
        .await
        .unwrap();
    let entry_id = snapshot
        .entries
        .iter()
        .find(|entry| entry.name == "article.txt")
        .unwrap()
        .id;
    let target = fm_transport_dto::DocumentSummaryTargetDto {
        workspace_id: workspace_id.into(),
        entry_id,
        location: Location::from_native_path(&source).unwrap().into(),
    };
    let preview = service
        .preview_document_summary(
            &HOST,
            fm_transport_dto::PreviewDocumentSummaryRequestDto {
                target: target.clone(),
                input_token_budget: 4_096,
                profile_id: None,
                include_images: false,
            },
        )
        .await
        .expect("foreground extracted text should not wait for derived vectors");
    assert!(preview.text_preview.contains("Opening evidence"));
    assert_eq!(missing_calls.load(Ordering::SeqCst), 1);
    assert!(
        service
            .get_document_summary(
                &HOST,
                fm_transport_dto::GetDocumentSummaryRequestDto { target },
            )
            .await
            .expect("missing derived summary is not a preview error")
            .is_none()
    );
    assert_eq!(missing_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn reconciliation_feeds_only_media_enabled_for_the_gemma_library() {
    let root = project_temp_dir("media-root-");
    for name in ["image.png", "sound.wav", "clip.mp4"] {
        std::fs::write(root.path().join(name), b"fixture-bytes").unwrap();
    }

    let state = project_temp_dir("media-state-");
    let library = library_with_model(
        &state,
        ModelIdentity::embeddinggemma_2(
            256,
            GemmaMediaSelection {
                images: true,
                audio: false,
                video: true,
            },
        )
        .unwrap(),
    );
    let root_id = enrol(
        &library,
        WorkspaceId::from(Uuid::from_u128(0x1910)),
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.observed_files, 2);
    assert_eq!(report.ingested_occurrences, 2);
}

#[tokio::test]
async fn enabling_media_indexes_only_newly_permitted_files_without_reindexing_text() {
    let root = project_temp_dir("incremental-media-root-");
    for (name, contents) in [
        ("note.txt", b"original text".as_slice()),
        ("image.png", b"image payload"),
        ("sound.wav", b"audio payload"),
        ("clip.mp4", b"video payload"),
    ] {
        std::fs::write(root.path().join(name), contents).unwrap();
    }
    let state = project_temp_dir("incremental-media-state-");
    let library = library_with_model(
        &state,
        ModelIdentity::embeddinggemma_2(
            256,
            GemmaMediaSelection {
                images: false,
                audio: false,
                video: false,
            },
        )
        .unwrap(),
    );
    let root_id = enrol(
        &library,
        WorkspaceId::from(Uuid::from_u128(0x1911)),
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = Arc::new(RemediatingDocumentCapability::new());
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone());
    let initial = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(initial.observed_files, 1);
    let revision = service
        .semantic_library_status(&HOST)
        .await
        .unwrap()
        .revision;
    let updated = service
        .update_semantic_gemma_media(
            &HOST,
            GemmaMediaSelection {
                images: true,
                audio: true,
                video: false,
            },
            revision,
            false,
        )
        .await
        .unwrap();
    assert_eq!(capability.restart_count.load(Ordering::SeqCst), 1);
    let mut ingested = capability.ingested_titles.lock().unwrap().clone();
    assert_eq!(ingested.first().map(String::as_str), Some("note.txt"));
    ingested[1..].sort();
    assert_eq!(ingested, ["note.txt", "image.png", "sound.wav"]);
    assert_eq!(
        updated.roots[0].reconciliation_generation,
        initial.reconciliation_generation
    );
    let health_before = capability.health_count.load(Ordering::SeqCst);
    let disabled = service
        .update_semantic_gemma_media(
            &HOST,
            GemmaMediaSelection {
                images: false,
                audio: true,
                video: false,
            },
            updated.revision,
            true,
        )
        .await
        .unwrap();
    assert!(!disabled.gemma_media.unwrap().images);
    assert_eq!(capability.restart_count.load(Ordering::SeqCst), 2);
    assert_eq!(
        capability.health_count.load(Ordering::SeqCst),
        health_before + 1
    );
}

#[tokio::test]
async fn media_only_reconciliation_preserves_invalid_facet_counts() {
    let root = project_temp_dir("media-facet-root-");
    std::fs::write(root.path().join("coverage.txt"), b"facet truncation").unwrap();
    std::fs::write(root.path().join("image.png"), b"image payload").unwrap();
    let state = project_temp_dir("media-facet-state-");
    let library = library_with_model(
        &state,
        ModelIdentity::embeddinggemma_2(
            256,
            GemmaMediaSelection {
                images: false,
                audio: false,
                video: false,
            },
        )
        .unwrap(),
    );
    let root_id = enrol(
        &library,
        WorkspaceId::from(Uuid::from_u128(0x1913)),
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FailingDocumentCapability {
        inner: FakeSemanticCapability::new(),
    }));
    let initial = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    let expected = (0..64)
        .map(|index| (format!("facet-{index:02}"), 1_u64))
        .collect();
    assert_eq!(initial.invalid_facet_counts, expected);
    assert!(initial.invalid_facet_counts_truncated);
    let before = service.semantic_library_status(&HOST).await.unwrap();
    assert_eq!(before.roots[0].invalid_facet_counts, expected);
    assert!(before.roots[0].invalid_facet_counts_truncated);

    let updated = service
        .update_semantic_gemma_media(
            &HOST,
            GemmaMediaSelection {
                images: true,
                audio: false,
                video: false,
            },
            before.revision,
            false,
        )
        .await
        .unwrap();
    assert_eq!(updated.roots[0].invalid_facet_counts, expected);
    assert!(updated.roots[0].invalid_facet_counts_truncated);
    let after = service.semantic_library_status(&HOST).await.unwrap();
    assert_eq!(after.roots[0].invalid_facet_counts, expected);
    assert!(after.roots[0].invalid_facet_counts_truncated);
}

#[tokio::test]
async fn reconciliation_scopes_pdf_image_consent_to_the_selected_gemma_library() {
    for images in [false, true] {
        let root = project_temp_dir("pdf-consent-root-");
        std::fs::write(root.path().join("report.pdf"), b"%PDF-1.7 synthetic").unwrap();
        std::fs::write(root.path().join("notes.txt"), b"Text-only notes").unwrap();
        let state = project_temp_dir("pdf-consent-state-");
        let library = library_with_model(
            &state,
            ModelIdentity::embeddinggemma_2(
                256,
                GemmaMediaSelection {
                    images,
                    audio: false,
                    video: false,
                },
            )
            .unwrap(),
        );
        let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1912));
        let location = Location::from_native_path(root.path()).unwrap();
        let context = SemanticFolderContext::new(workspace_id, location.clone());
        let page_budget = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            None
        } else {
            Some(CPU_PDF_IMAGE_PAGE_BUDGET)
        };
        let preview = library
            .preview_enrolment_with_pdf_image_policy(
                &HOST,
                context.clone(),
                true,
                images,
                if images { page_budget } else { None },
            )
            .unwrap();
        let status = library
            .confirm_enrolment(
                &HOST,
                &preview.confirmation_id,
                preview.policy_revision,
                &context,
            )
            .unwrap();
        let root_id = status
            .roots
            .iter()
            .find(|candidate| candidate.location == location)
            .expect("newly enrolled root")
            .id
            .parse()
            .unwrap();
        let capability = Arc::new(RemediatingDocumentCapability::new());
        let service = FileManagerService::new(
            RuntimeKindDto::Tauri,
            state.path().join("workspaces"),
            state.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(capability.clone());

        service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await
            .unwrap();
        let captured = capability.ingested_pdf_consents.lock().unwrap();
        assert!(captured.contains(&("report.pdf".to_owned(), images)));
        assert!(captured.contains(&("notes.txt".to_owned(), false)));
    }
}

#[cfg(all(unix, feature = "gemma-native"))]
#[tokio::test]
#[ignore = "requires a signed Gemma worker, runtime, and verified original model files"]
async fn enrolled_gemma_media_crosses_provider_worker_and_authorized_search() {
    use image::{ImageBuffer, ImageFormat, Rgb};

    let files: BTreeMap<String, std::path::PathBuf> = serde_json::from_str(
        &std::env::var("PROCYON_GEMMA_PACKAGED_FILES").expect("verified original-file paths"),
    )
    .unwrap();
    let model = GemmaNativeFiles::from_original_files(&files).unwrap();
    let root = project_temp_dir("gemma-host-media-");
    let state = project_temp_dir("gemma-host-state-");
    let runtime = project_temp_dir("gemma-host-runtime-");
    let image = ImageBuffer::from_fn(128, 96, |x, y| {
        Rgb([
            ((x * 2 + y) % 256) as u8,
            ((x + y * 2) % 256) as u8,
            ((x + y) % 256) as u8,
        ])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    for (name, bytes) in [
        ("photo.png", png.into_inner()),
        (
            "sound.mp3",
            include_bytes!("../../fm-semantic-worker/tests/fixtures/gemma-audio-440hz-44k.mp3")
                .to_vec(),
        ),
        (
            "clip.mp4",
            include_bytes!("../../fm-semantic-worker/tests/fixtures/gemma-video-2s.mp4").to_vec(),
        ),
        (
            "notes.txt",
            b"Searchable notes about the enrolled media.".to_vec(),
        ),
    ] {
        std::fs::write(root.path().join(name), bytes).unwrap();
    }
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1911));
    let library = library_with_model(
        &state,
        ModelIdentity::embeddinggemma_2(
            128,
            GemmaMediaSelection {
                images: true,
                audio: true,
                video: true,
            },
        )
        .unwrap(),
    );
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let launch = ManagedWorkerLaunch::new_gemma(
        std::env::var("PROCYON_SEMANTIC_PRODUCTION_WORKER")
            .expect("signed packaged worker")
            .into(),
        state.path().join("worker-data"),
        std::env::var("PROCYON_SEMANTIC_PRODUCTION_NATIVE_DIRECTORY")
            .expect("verified native runtime directory")
            .into(),
        model,
        128,
        GemmaMedia {
            images: true,
            audio: true,
            video: true,
        },
    );
    let resolver: ManagedWorkerResolver = Arc::new(move || Ok(launch.clone()));
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(IpcSemanticCapability::desktop_managed(
        runtime.path(),
        resolver,
    )));

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.observed_files, 4);
    assert_eq!(report.ingested_occurrences, 4, "{report:?}");
    assert_eq!(report.failed_occurrences, 0, "{report:?}");
    assert_eq!(report.excluded_occurrences, 0, "{report:?}");
    let roots = service
        .list_knowledge_roots(
            &HOST,
            fm_transport_dto::ListKnowledgeRootsRequestDto {
                workspace_id: workspace_id.into_inner(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        roots[0].confirmed_completed_sources, 4,
        "all four modalities completed"
    );
    #[cfg(target_os = "macos")]
    assert!(
        std::fs::read_to_string(runtime.path().join("gemma-backend"))
            .unwrap()
            .contains("FP32 Metal"),
        "the signed macOS worker did not select Metal for the mixed-media library"
    );
    let results = service
        .semantic_query(SemanticQuery {
            scope: SemanticScope::new(
                TenantId::new(workspace_id.to_string()),
                WorkerLibraryId::new(report.library_id.clone()),
            ),
            request_id: SemanticOperationId::new("media-host-query"),
            text: "search enrolled media".to_owned(),
            concept: None,
            maximum_results: 10,
        })
        .await
        .unwrap();
    let mut image_source_id = None;
    for (name, media_type) in [
        ("photo.png", "image/png"),
        ("sound.mp3", "audio/mpeg"),
        ("clip.mp4", "video/mp4"),
        ("notes.txt", "text/plain"),
    ] {
        let result = results
            .iter()
            .find(|result| {
                result
                    .metadata
                    .get("media_type")
                    .is_some_and(|kind| kind == media_type)
            })
            .unwrap_or_else(|| panic!("enrolled {name} was not returned: {results:?}"));
        if name == "photo.png" {
            image_source_id = result.metadata.get("semantic.sourceId").cloned();
        }
        let resolved = service
            .resolve_rag_citation(
                &HOST,
                ResolveRagCitationRequestDto {
                    workspace_id: workspace_id.into_inner(),
                    source_id: result.metadata.get("semantic.sourceId").unwrap().clone(),
                },
            )
            .await
            .unwrap();
        let location: Location = resolved.location.into();
        assert!(location.uri.ends_with(name), "{location:?}");
        assert!(resolved.available);
    }
    let outside = service
        .semantic_query(SemanticQuery {
            scope: SemanticScope::new(
                TenantId::new("other-workspace"),
                WorkerLibraryId::new(report.library_id),
            ),
            request_id: SemanticOperationId::new("media-host-other-workspace"),
            text: "photo.png".to_owned(),
            concept: None,
            maximum_results: 10,
        })
        .await
        .unwrap();
    assert!(outside.is_empty(), "unenrolled workspace saw media");

    std::fs::remove_file(root.path().join("photo.png")).unwrap();
    let after_deletion = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after_deletion.observed_files, 3);
    assert!(matches!(
        service
            .resolve_rag_citation(
                &HOST,
                ResolveRagCitationRequestDto {
                    workspace_id: workspace_id.into_inner(),
                    source_id: image_source_id.expect("indexed image source"),
                },
            )
            .await,
        Err(fm_application::ApplicationError::NotFound)
    ));
    let root_location: fm_transport_dto::LocationDto =
        Location::from_native_path(root.path()).unwrap().into();
    let remaining = service
        .start_search(StartSearchRequestDto {
            workspace_id: workspace_id.into_inner(),
            roots: vec![root_location.clone()],
            query: String::new(),
            content_query: None,
            content_regex: false,
            content_case_sensitive: false,
            content_whole_word: false,
            recurse: true,
            show_hidden: false,
            structured_query: Some(SearchQueryDto {
                schema_version: 2,
                mode: SearchModeDto::Semantic,
                scope: SearchScopeDto {
                    excluded_file_names: Vec::new(),
                    excluded_directory_names: Vec::new(),
                    locations: vec![root_location],
                    recurse: true,
                    show_hidden: false,
                    respect_ignore_files: false,
                },
                name: None,
                entry_kinds: Vec::new(),
                mime_types: Vec::new(),
                min_size_bytes: None,
                max_size_bytes: None,
                modified_after: None,
                modified_before: None,
                content: None,
                semantic: Some(SearchSemanticPredicateDto {
                    similar_to: None,
                    query: "photo.png".to_owned(),
                    library_id: after_deletion.library_id,
                    scope: SemanticSearchScopeDto::CurrentFolder,
                    enrolled_root_ids: Vec::new(),
                    selected_concept: None,
                }),
                concept: None,
                git_statuses: Vec::new(),
                tags: Vec::new(),
                metadata: BTreeMap::new(),
            }),
        })
        .await
        .unwrap();
    assert_eq!(
        remaining.semantic_results.len(),
        3,
        "the audio, video, and text should remain visible after image deletion: {remaining:?}"
    );
    assert!(
        remaining
            .semantic_results
            .iter()
            .all(|result| !result.location.uri.ends_with("photo.png")),
        "deleted image was still visible in file-primary search: {remaining:?}"
    );
    service
        .semantic_shutdown(Duration::from_secs(10))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(12), async {
        while runtime.path().join("worker.pid").exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("signed worker stopped before temporary index cleanup");
}

#[cfg(feature = "gemma-native")]
#[tokio::test]
#[ignore = "requires an exact signed PDFium-enabled Gemma worker and verified original model files"]
async fn enrolled_synthetic_scan_keeps_pdf_page_citation_and_revokes_deleted_source() {
    qualify_enrolled_synthetic_scan(1).await;
}

#[cfg(feature = "gemma-native")]
#[tokio::test]
#[ignore = "requires an exact signed PDFium-enabled Gemma worker and installed Gemma originals"]
async fn enrolled_synthetic_scan_sample_reindexes_and_revokes_deleted_source() {
    qualify_enrolled_synthetic_scan(8).await;
}

#[cfg(feature = "gemma-native")]
async fn qualify_enrolled_synthetic_scan(pages: u32) {
    let files: BTreeMap<String, std::path::PathBuf> = serde_json::from_str(
        &std::env::var("PROCYON_GEMMA_PACKAGED_FILES").expect("verified installed original files"),
    )
    .unwrap();
    let model = GemmaNativeFiles::from_original_files(&files).unwrap();
    let root = project_temp_dir("gemma-host-scan-");
    let state = project_temp_dir("gemma-host-scan-state-");
    let runtime = project_temp_dir("gemma-host-scan-runtime-");
    let source = root.path().join("synthetic-scan.pdf");
    let generator =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/generate-large-pdf-fixture.mjs");
    let output = std::process::Command::new("node")
        .arg(&generator)
        .args(["--variant", "rle-scan", "--pages"])
        .arg(pages.to_string())
        .arg("--output")
        .arg(&source)
        .output()
        .expect("generate synthetic scan sample");
    assert!(
        output.status.success(),
        "synthetic scan generation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let source_bytes = std::fs::metadata(&source).unwrap().len();
    if pages == 8 {
        assert_eq!(source_bytes, 3_967_050);
    }
    let mut hasher = Sha256::new();
    let mut input = std::fs::File::open(&source).unwrap();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut input, &mut buffer).unwrap();
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let source_sha256 = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if pages == 8 {
        assert_eq!(
            source_sha256,
            "6fd090eee5fcdd7e547c8787f8ada4465e896fcff190b84e2b2f49e9c5b3d690"
        );
    }
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1913));
    let library = library_with_model(
        &state,
        ModelIdentity::embeddinggemma_2(
            128,
            GemmaMediaSelection {
                images: true,
                audio: false,
                video: false,
            },
        )
        .unwrap(),
    );
    let root_id = enrol_with_pdf_image_policy(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let launch = ManagedWorkerLaunch::new_gemma(
        std::env::var("PROCYON_SEMANTIC_PRODUCTION_WORKER")
            .expect("signed installed worker")
            .into(),
        state.path().join("worker-data"),
        std::env::var("PROCYON_SEMANTIC_PRODUCTION_NATIVE_DIRECTORY")
            .expect("verified native runtime directory")
            .into(),
        model,
        128,
        GemmaMedia {
            images: true,
            audio: false,
            video: false,
        },
    );
    let resolver: ManagedWorkerResolver = Arc::new(move || Ok(launch.clone()));
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(IpcSemanticCapability::desktop_managed(
        runtime.path(),
        resolver,
    )));
    let sampler_stop = Arc::new(AtomicBool::new(false));
    let sampler = tokio::spawn(sample_installed_pdf_processes(
        Some(runtime.path().join("worker.pid")),
        Arc::clone(&sampler_stop),
    ));
    let started = Instant::now();
    let indexed = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .expect("index enrolled synthetic scan");
    assert_eq!(indexed.ingested_occurrences, 1, "{indexed:?}");
    assert_eq!(indexed.failed_occurrences, 0, "{indexed:?}");
    let elapsed_seconds = started.elapsed().as_secs_f64();
    let backend = std::fs::read_to_string(runtime.path().join("gemma-backend"))
        .expect("installed worker reports selected compute backend");
    let expected_image_pages = if backend.contains("CPU") {
        pages.min(fm_semantic_library::CPU_PDF_IMAGE_PAGE_BUDGET)
    } else if backend.contains("Metal") {
        pages
    } else {
        panic!("installed worker reported an unknown compute backend: {backend}");
    };
    let expected_skipped_pages = pages - expected_image_pages;
    let results = service
        .semantic_query(SemanticQuery {
            scope: SemanticScope::new(
                fm_application::semantic::TenantId::new(workspace_id.to_string()),
                fm_application::semantic::LibraryId::new(indexed.library_id.clone()),
            ),
            request_id: SemanticOperationId::new("host-synthetic-scan-query"),
            text: "synthetic image page".to_owned(),
            concept: None,
            maximum_results: 10,
        })
        .await
        .expect("query indexed PDF image");
    let image = results
        .iter()
        .find(|result| {
            result
                .metadata
                .get("semantic.provenance")
                .is_some_and(|provenance| provenance.contains("pdfPageRender"))
        })
        .unwrap_or_else(|| panic!("PDF image evidence was not returned: {results:?}"));
    let provenance: serde_json::Value =
        serde_json::from_str(image.metadata.get("semantic.provenance").unwrap()).unwrap();
    assert_eq!(provenance["value"]["kind"], "pdfPageRender");
    let hit_page = provenance["value"]["page_number"].as_u64().unwrap();
    assert!(hit_page >= 1 && hit_page <= u64::from(pages));
    assert_page_image_coverage(&state, expected_image_pages, expected_skipped_pages);
    let mut source_id = image.metadata.get("semantic.sourceId").unwrap().clone();
    let outside = service
        .semantic_query(SemanticQuery {
            scope: SemanticScope::new(
                fm_application::semantic::TenantId::new("unenrolled-workspace"),
                fm_application::semantic::LibraryId::new(indexed.library_id),
            ),
            request_id: SemanticOperationId::new("host-scan-outside-query"),
            text: "synthetic image page".to_owned(),
            concept: None,
            maximum_results: 10,
        })
        .await
        .expect("query non-enrolled workspace");
    assert!(
        outside.is_empty(),
        "PDF image escaped its enrolled workspace"
    );
    let resolved = service
        .resolve_rag_citation(
            &HOST,
            ResolveRagCitationRequestDto {
                workspace_id: workspace_id.into_inner(),
                source_id: source_id.clone(),
            },
        )
        .await
        .expect("resolve authorized page citation");
    let location: Location = resolved.location.into();
    assert_eq!(location, Location::from_native_path(&source).unwrap());
    assert!(resolved.available);
    let replacement_verified = pages > 1;
    if replacement_verified {
        let replacement = state.path().join("replacement-synthetic-scan.pdf");
        let output = std::process::Command::new("node")
            .arg(&generator)
            .args(["--variant", "rle-scan", "--pages", "2", "--output"])
            .arg(&replacement)
            .output()
            .expect("generate edited synthetic scan");
        assert!(
            output.status.success(),
            "edited scan generation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::copy(replacement, &source).expect("replace synthetic scan before reconciliation");
        let updated = service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await
            .expect("reindex edited synthetic scan");
        assert_eq!(updated.ingested_occurrences, 1, "{updated:?}");
        assert_eq!(updated.failed_occurrences, 0, "{updated:?}");
        assert_page_image_coverage(&state, 2, 0);
        let results = service
            .semantic_query(SemanticQuery {
                scope: SemanticScope::new(
                    fm_application::semantic::TenantId::new(workspace_id.to_string()),
                    fm_application::semantic::LibraryId::new(updated.library_id),
                ),
                request_id: SemanticOperationId::new("host-edited-scan-query"),
                text: "synthetic image page".to_owned(),
                concept: None,
                maximum_results: 10,
            })
            .await
            .expect("query edited PDF images");
        let published = results
            .iter()
            .flat_map(|result| {
                serde_json::from_str::<serde_json::Value>(
                    result
                        .metadata
                        .get("semantic.evidence")
                        .expect("file result includes supporting evidence"),
                )
                .expect("valid semantic evidence")
                .as_array()
                .expect("semantic evidence is an array")
                .clone()
            })
            .map(|evidence| {
                let provenance = &evidence["provenance"];
                assert_eq!(provenance["value"]["kind"], "pdfPageRender");
                (
                    provenance["value"]["page_number"]
                        .as_u64()
                        .expect("edited scan page citation"),
                    evidence["sourceId"]
                        .as_str()
                        .expect("edited scan source id")
                        .to_owned(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            published.len(),
            2,
            "one current evidence item per edited page"
        );
        assert_eq!(
            published
                .iter()
                .map(|(page, _)| *page)
                .collect::<std::collections::BTreeSet<_>>(),
            [1, 2].into_iter().collect(),
            "only current edited scan pages are searchable"
        );
        source_id = published
            .iter()
            .find(|(page, _)| *page == 2)
            .unwrap()
            .1
            .clone();
    }
    std::fs::remove_file(&source).unwrap();
    service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .expect("reconcile deleted scan");
    assert!(matches!(
        service
            .resolve_rag_citation(
                &HOST,
                ResolveRagCitationRequestDto {
                    workspace_id: workspace_id.into_inner(),
                    source_id,
                },
            )
            .await,
        Err(fm_application::ApplicationError::NotFound)
    ));
    service
        .semantic_shutdown(Duration::from_secs(10))
        .await
        .unwrap();
    sampler_stop.store(true, Ordering::Release);
    let (host_peak_rss_bytes, worker_peak_rss_bytes) = sampler.await.unwrap();
    assert!(host_peak_rss_bytes > 0, "host RSS was not sampled");
    assert!(worker_peak_rss_bytes > 0, "worker RSS was not sampled");
    tokio::time::timeout(Duration::from_secs(12), async {
        while runtime.path().join("worker.pid").exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("installed worker exited before isolated index cleanup");
    let report_variable = if pages == 8 {
        "PROCYON_GEMMA_PDF_HOST_SAMPLE_REPORT"
    } else {
        "PROCYON_GEMMA_PDF_HOST_REPORT"
    };
    if let Some(path) = std::env::var_os(report_variable) {
        std::fs::write(
            path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "scope": if pages == 8 {
                    "installed-host-vfs-8-page-synthetic-pdf-sample"
                } else {
                    "installed-host-vfs-one-page-synthetic-pdf-smoke"
                },
                "pageCount": pages,
                "imageEvidenceCount": expected_image_pages,
                "pdfImageSkippedPages": expected_skipped_pages,
                "backend": backend.trim(),
                "completeGenerationVerified": true,
                "sourceBytes": source_bytes,
                "sourceSha256": source_sha256,
                "elapsedSeconds": elapsed_seconds,
                "secondsPerPage": elapsed_seconds / f64::from(pages),
                "pagesPerSecond": f64::from(pages) / elapsed_seconds,
                "secondsPerImagePage": elapsed_seconds / f64::from(expected_image_pages),
                "imagePagesPerSecond": f64::from(expected_image_pages) / elapsed_seconds,
                "hostPeakRssBytes": host_peak_rss_bytes,
                "workerPeakRssBytes": worker_peak_rss_bytes,
                "peakRssMethod": "200ms sysinfo host and worker RSS samples; transient peaks may be missed",
                "hostVfsVerified": true,
                "workspaceIsolationVerified": true,
                "replacementVerified": replacement_verified,
                "deletionVerified": true,
                "currentContentAndDeletionVerified": replacement_verified,
                "limitations": if pages == 8 {
                    "Eight-page Tauri sample verifies replacement, page citations and deletion. CPU fallback indexes only the first four page images and discloses skipped pages; PDF text remains indexed. Full 354-page CPU throughput is a known limitation, not release-gating. No measured anonymous temporary disk, browser-server navigation, rollback, or query-quality approval."
                } else {
                    "One-page Tauri smoke checks deletion; no measured anonymous temporary disk, browser-server navigation, rollback, or CPU fallback qualification."
                }
            }))
            .unwrap(),
        )
        .unwrap();
    }
}

#[cfg(feature = "gemma-native")]
fn assert_page_image_coverage(state: &TempDir, expected_images: u32, expected_skipped: u32) {
    let indexes = std::fs::read_dir(state.path().join("worker-data/indexes"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("catalog.sqlite"))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    assert_eq!(indexes.len(), 1, "one isolated installed Gemma index");
    let catalog = rusqlite::Connection::open(&indexes[0]).unwrap();
    let mut query = catalog
        .prepare(
            "SELECT r.provenance FROM records r
             JOIN generations g ON g.tenant_id = r.tenant_id
               AND g.library_id = r.library_id AND g.document_id = r.document_id
               AND g.generation = r.generation
             JOIN occurrences o ON o.tenant_id = r.tenant_id
               AND o.library_id = r.library_id AND o.document_id = r.document_id
               AND o.occurrence_id = r.occurrence_id
               AND o.generation = r.generation
             WHERE r.record_kind = 'pdf_image' AND g.state = 'complete'",
        )
        .unwrap();
    let page_numbers = query
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|record| {
            let provenance: serde_json::Value = serde_json::from_str(&record.unwrap()).unwrap();
            assert_eq!(provenance["value"]["kind"], "pdfPageRender");
            provenance["value"]["page_number"].as_u64().unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(page_numbers.len(), expected_images as usize);
    assert_eq!(
        page_numbers
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        (1..=u64::from(expected_images)).collect(),
        "published scan pages follow the active CPU/Metal image budget"
    );
    let skipped_pages: Option<i64> = catalog
        .query_row(
            "SELECT pdf_image_skipped_pages FROM generations WHERE state = 'complete'
             ORDER BY generation DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(skipped_pages, Some(i64::from(expected_skipped)));
}

#[cfg(feature = "gemma-native")]
fn enrol_with_pdf_image_policy(
    library: &SemanticLibraryService,
    workspace_id: WorkspaceId,
    root: Location,
) -> RootId {
    let context = SemanticFolderContext::new(workspace_id, root.clone());
    let budget = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        None
    } else {
        Some(fm_semantic_library::CPU_PDF_IMAGE_PAGE_BUDGET)
    };
    let preview = library
        .preview_enrolment_with_pdf_image_policy(&HOST, context.clone(), true, true, budget)
        .unwrap();
    let status = library
        .confirm_enrolment(
            &HOST,
            &preview.confirmation_id,
            preview.policy_revision,
            &context,
        )
        .unwrap();
    status
        .roots
        .iter()
        .find(|candidate| candidate.location == root)
        .expect("newly enrolled root")
        .id
        .parse()
        .unwrap()
}

fn enrol(library: &SemanticLibraryService, workspace_id: WorkspaceId, root: Location) -> RootId {
    let context = SemanticFolderContext::new(workspace_id, root.clone());
    let preview = library
        .preview_enrolment(&HOST, context.clone(), true)
        .unwrap();
    let status = library
        .confirm_enrolment(
            &HOST,
            &preview.confirmation_id,
            preview.policy_revision,
            &context,
        )
        .unwrap();
    status
        .roots
        .iter()
        .find(|candidate| candidate.location == root)
        .expect("newly enrolled root")
        .id
        .parse()
        .unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn gitignore_rules_filter_recursive_indexing_and_prune_previous_observations() {
    let root = project_temp_dir("gitignore-root-");
    let repo = git2::Repository::init(root.path()).unwrap();
    std::fs::create_dir(root.path().join("private")).unwrap();
    std::fs::create_dir(root.path().join("nested")).unwrap();
    for path in [
        "tracked.txt",
        "ignored.txt",
        "visible.md",
        "private/inside.md",
        "private/tracked.md",
        "nested/ignored.txt",
        "nested/keep.txt",
    ] {
        std::fs::write(root.path().join(path), format!("semantic {path}")).unwrap();
    }
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("tracked.txt")).unwrap();
    index.add_path(Path::new("private/tracked.md")).unwrap();
    index.write().unwrap();
    std::fs::write(root.path().join(".gitignore"), "*.txt\nprivate/\n").unwrap();
    std::fs::write(root.path().join("nested/.gitignore"), "!keep.txt\n").unwrap();
    assert!(
        repo.index()
            .unwrap()
            .get_path(Path::new("tracked.txt"), 0)
            .is_some()
    );

    let state = project_temp_dir("gitignore-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1991));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));

    let first = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        first.observed_files, 4,
        "tracked files and nested negation survive"
    );
    assert!(
        first
            .skipped_reason_counts
            .iter()
            .any(|count| { count.reason == EligibilityReason::GitIgnored && count.count >= 3 })
    );
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences,
        4
    );
    let results = service
        .semantic_query(SemanticQuery {
            scope: SemanticScope::new(
                TenantId::new(workspace_id.to_string()),
                WorkerLibraryId::new(first.library_id.clone()),
            ),
            request_id: SemanticOperationId::new("gitignore-before"),
            text: "semantic".into(),
            concept: None,
            maximum_results: 10,
        })
        .await
        .unwrap();
    let mut visible_source = None;
    for result in results {
        let source_id = result.metadata.get("source_id").unwrap().clone();
        let resolved = service
            .resolve_rag_citation(
                &HOST,
                ResolveRagCitationRequestDto {
                    workspace_id: workspace_id.into_inner(),
                    source_id: source_id.clone(),
                },
            )
            .await
            .unwrap();
        if resolved.location.uri.ends_with("/visible.md") {
            visible_source = Some(source_id);
        }
    }
    let visible_source = visible_source.expect("visible source was indexed");

    std::fs::write(
        root.path().join(".gitignore"),
        "*.txt\nprivate/\nvisible.md\n",
    )
    .unwrap();
    let second = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(second.observed_files, 3);
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences,
        3,
        "a newly ignored file must not remain searchable in the authoritative catalog"
    );
    assert!(matches!(
        service
            .resolve_rag_citation(
                &HOST,
                ResolveRagCitationRequestDto {
                    workspace_id: workspace_id.into_inner(),
                    source_id: visible_source,
                },
            )
            .await,
        Err(fm_application::ApplicationError::NotFound)
    ));
}

#[tokio::test]
async fn non_repository_content_and_explicit_gitignore_include_remain_indexable() {
    let root = project_temp_dir("include-root-");
    let repo = git2::Repository::init(root.path()).unwrap();
    std::fs::create_dir(root.path().join("drafts")).unwrap();
    std::fs::write(root.path().join(".gitignore"), "drafts/\n").unwrap();
    std::fs::write(root.path().join("drafts/note.md"), "semantic draft").unwrap();
    std::fs::write(root.path().join(".secret.md"), "semantic secret").unwrap();
    let state = project_temp_dir("include-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1992));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let revision = library.status(&HOST).unwrap().revision;
    library
        .update_eligibility_overrides(
            &HOST,
            root_id,
            workspace_id,
            revision,
            BTreeMap::from([(EligibilityReason::GitIgnored, EligibilityOverride::Include)]),
        )
        .unwrap();
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));
    assert_eq!(
        service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await
            .unwrap()
            .observed_files,
        1
    );
    drop(repo);

    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("note.md"), "semantic non git").unwrap();
    std::fs::write(outside.path().join(".gitignore"), "*.md\n").unwrap();
    let subrepo = outside.path().join("subrepo");
    std::fs::create_dir(&subrepo).unwrap();
    git2::Repository::init(&subrepo).unwrap();
    std::fs::write(subrepo.join(".gitignore"), "*.md\n").unwrap();
    std::fs::write(subrepo.join("ignored.md"), "semantic subrepo").unwrap();
    let state = project_temp_dir("non-repo-state-");
    let library = self::library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(outside.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.observed_files, 1);
    assert!(
        report
            .skipped_reason_counts
            .iter()
            .any(|count| count.reason == EligibilityReason::GitIgnored)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn recursive_indexing_filters_entries_and_resolves_search_evidence() {
    let root = project_temp_dir("root-");
    std::fs::create_dir_all(root.path().join("nested")).unwrap();
    std::fs::create_dir_all(root.path().join(".private")).unwrap();
    std::fs::create_dir_all(root.path().join("node_modules")).unwrap();
    std::fs::write(
        root.path().join("welcome.txt"),
        "The orchard contains semantic apples.",
    )
    .unwrap();
    std::fs::write(
        root.path().join("nested/notes.md"),
        "A nested semantic pear document.",
    )
    .unwrap();
    std::fs::write(root.path().join(".hidden.txt"), "semantic secret").unwrap();
    std::fs::write(root.path().join(".private/inside.txt"), "semantic private").unwrap();
    std::fs::write(
        root.path().join("node_modules/dependency.txt"),
        "semantic dependency",
    )
    .unwrap();
    std::fs::write(root.path().join("unsupported.bin"), b"\0\x01semantic").unwrap();
    std::os::unix::fs::symlink("welcome.txt", root.path().join("linked.txt")).unwrap();

    let state = project_temp_dir("state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1900));
    let second_workspace_id = WorkspaceId::from(Uuid::from_u128(0x1902));
    let root_location = Location::from_native_path(root.path()).unwrap();
    let library = library(&state);
    let root_id = enrol(&library, workspace_id, root_location.clone());
    assert_eq!(enrol(&library, second_workspace_id, root_location), root_id);
    let fake = Arc::new(FakeSemanticCapability::new());
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(fake);

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(report.observed_files, 2);
    assert_eq!(report.ingested_occurrences, 4);
    assert_eq!(report.reconciliation_generation, 1);
    assert_eq!(
        report.tenant_ids,
        vec![workspace_id.to_string(), second_workspace_id.to_string()]
    );
    assert!(
        report
            .skipped_reason_counts
            .iter()
            .any(|count| count.reason == EligibilityReason::Hidden && count.count >= 2)
    );
    assert!(
        report
            .skipped_reason_counts
            .iter()
            .any(|count| count.reason == EligibilityReason::UnsupportedMime && count.count >= 1)
    );
    assert!(report.skipped_reason_counts.iter().any(|count| {
        count.reason == EligibilityReason::DependencyDirectory && count.count >= 1
    }));
    assert!(report.skipped_reason_counts.iter().any(|count| {
        count.reason == EligibilityReason::SymlinkOutsideRoot && count.count >= 1
    }));

    for workspace_id in [workspace_id, second_workspace_id] {
        let results = service
            .semantic_query(SemanticQuery {
                scope: SemanticScope::new(
                    TenantId::new(workspace_id.to_string()),
                    WorkerLibraryId::new(report.library_id.clone()),
                ),
                request_id: SemanticOperationId::new(format!("integration-query-{workspace_id}")),
                text: "semantic".to_owned(),
                concept: None,
                maximum_results: 10,
            })
            .await
            .unwrap();
        assert_eq!(results.len(), 2);
        for result in results {
            assert!(!result.metadata.contains_key("uri"));
            assert!(
                !result
                    .metadata
                    .iter()
                    .any(|(key, value)| { key != "title" && value.contains("welcome.txt") })
            );
            let source_id = result.metadata.get("source_id").unwrap().clone();
            let resolved = service
                .resolve_rag_citation(
                    &HOST,
                    ResolveRagCitationRequestDto {
                        workspace_id: workspace_id.into_inner(),
                        source_id,
                    },
                )
                .await
                .unwrap();
            let location: Location = resolved.location.into();
            assert!(location.uri.ends_with("/welcome.txt") || location.uri.ends_with("/notes.md"));
            assert!(resolved.available);
        }
    }
}

#[tokio::test]
async fn negotiated_large_pdf_is_streamed_from_enrolled_local_root() {
    let root = project_temp_dir("large-pdf-stream-root-");
    let source_bytes = 65 * 1024 * 1024;
    std::fs::File::create(root.path().join("synthetic.pdf"))
        .unwrap()
        .set_len(source_bytes)
        .unwrap();
    let state = project_temp_dir("large-pdf-stream-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1909));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = Arc::new(NegotiatedPdfCapability {
        inner: FakeSemanticCapability::new(),
        streamed_bytes: Mutex::new(None),
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone());

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(report.observed_files, 1);
    assert_eq!(report.ingested_occurrences, 1);
    assert_eq!(report.failed_occurrences, 0);
    assert_eq!(
        *capability.streamed_bytes.lock().unwrap(),
        Some(source_bytes)
    );
    assert!(
        report
            .skipped_reason_counts
            .iter()
            .all(|count| count.reason != EligibilityReason::Oversized)
    );
}

#[tokio::test]
async fn cancelled_indexing_never_commits_a_reconciliation() {
    let root = project_temp_dir("cancel-root-");
    std::fs::write(root.path().join("document.txt"), "semantic content").unwrap();
    let state = project_temp_dir("cancel-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1901));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));
    let cancellation = CancellationToken::new();
    cancellation.cancel();

    let error = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, cancellation)
        .await
        .unwrap_err();

    assert!(matches!(error, SemanticIndexingError::Cancelled));
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].reconciliation_generation,
        0
    );
}

#[tokio::test]
async fn one_failed_document_does_not_abort_the_root_reconciliation() {
    let root = project_temp_dir("partial-root-");
    std::fs::write(root.path().join("good.txt"), "searchable semantic content").unwrap();
    std::fs::write(root.path().join("bad.txt"), "conversion fails").unwrap();
    std::fs::File::create(root.path().join("oversized.txt"))
        .unwrap()
        .set_len(65 * 1024 * 1024)
        .unwrap();
    std::fs::File::create(root.path().join("oversized.pdf"))
        .unwrap()
        .set_len(65 * 1024 * 1024)
        .unwrap();
    let state = project_temp_dir("partial-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1903));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FailingDocumentCapability {
        inner: FakeSemanticCapability::new(),
    }));
    let mut events = service
        .event_bus()
        .subscribe(SessionId::new("partial-root"), [], Some(0));

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(report.observed_files, 2);
    assert_eq!(report.ingested_occurrences, 1);
    assert_eq!(report.failed_occurrences, 1);
    assert_eq!(
        report.failure_details,
        ["page 33 image 1 exceeds the PDF visual limit; no partial generation published"]
    );
    assert!(!report.failure_details_truncated);
    // One failed source for the file, with the worker's reason; the count is per file.
    assert_eq!(report.failed_sources.len(), 1, "{report:?}");
    assert_eq!(report.failed_sources[0].reason, report.failure_details[0]);
    let roots = service
        .list_knowledge_roots(
            &HOST,
            fm_transport_dto::ListKnowledgeRootsRequestDto {
                workspace_id: workspace_id.into_inner(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        roots[0].confirmed_completed_sources, 1,
        "failed observation is not indexed"
    );
    assert_eq!(
        crate::library(&state).status(&HOST).unwrap().roots[0].completed_occurrences_by_workspace
            [&workspace_id.into_inner()],
        1,
        "completion receipt survives reopening the library"
    );
    let failed_count = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let SubscriptionEvent::Event(envelope) = events.recv().await.unwrap() else {
                continue;
            };
            if let BackendEventPayload::SemanticIngestionProgress { stage, errors, .. } =
                envelope.payload
                && stage == "complete"
                && errors > 0
            {
                break errors;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(failed_count, 1);
    assert_eq!(
        report
            .skipped_reason_counts
            .iter()
            .find(|count| count.reason == EligibilityReason::Oversized)
            .map(|count| count.count),
        Some(2)
    );
    let persisted = crate::library(&state).status(&HOST).unwrap();
    assert_eq!(
        persisted.roots[0]
            .eligibility_reason_counts
            .iter()
            .find(|count| count.reason == EligibilityReason::Oversized)
            .map(|count| count.count),
        Some(2),
        "the 64 MiB exclusion remains discoverable after reopening"
    );
    assert_eq!(report.reconciliation_generation, 1);

    std::fs::remove_file(root.path().join("oversized.txt")).unwrap();
    std::fs::remove_file(root.path().join("oversized.pdf")).unwrap();
    service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert!(
        crate::library(&state).status(&HOST).unwrap().roots[0]
            .eligibility_reason_counts
            .iter()
            .all(|count| count.reason != EligibilityReason::Oversized),
        "a completed reconciliation clears obsolete oversized exclusions"
    );
}

#[tokio::test]
async fn completed_pdf_coverage_omissions_are_not_reported_as_failures_on_either_host() {
    let root = project_temp_dir("coverage-root-");
    std::fs::write(root.path().join("scan.pdf"), "coverage incomplete").unwrap();
    for runtime in [RuntimeKindDto::Tauri, RuntimeKindDto::BrowserServer] {
        let state = project_temp_dir("coverage-state-");
        let workspace_id = WorkspaceId::from(Uuid::from_u128(0x244));
        let library = library(&state);
        let root_id = enrol(
            &library,
            workspace_id,
            Location::from_native_path(root.path()).unwrap(),
        );
        let service = FileManagerService::new(
            runtime,
            state.path().join("workspaces"),
            state.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(Arc::new(FailingDocumentCapability {
            inner: FakeSemanticCapability::new(),
        }));
        let report = service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(report.ingested_occurrences, 1);
        assert_eq!(report.failed_occurrences, 0);
        assert_eq!(
            report.coverage_details,
            ["page 3 has no searchable image evidence"]
        );
        assert!(!report.coverage_details_truncated);
        assert_eq!(
            report.invalid_facet_counts,
            BTreeMap::from([("published_at".to_owned(), 2)])
        );
        let status = service.semantic_library_status(&HOST).await.unwrap();
        assert_eq!(
            status.roots[0].invalid_facet_counts,
            BTreeMap::from([("published_at".to_owned(), 2)])
        );
    }
}

#[tokio::test]
async fn invalid_facet_key_cap_is_visible_in_report_and_root_status() {
    let root = project_temp_dir("facet-cap-root-");
    std::fs::write(root.path().join("feed.txt"), b"facet truncation").unwrap();
    let state = project_temp_dir("facet-cap-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x245));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FailingDocumentCapability {
        inner: FakeSemanticCapability::new(),
    }));

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.invalid_facet_counts.len(), 64);
    assert!(report.invalid_facet_counts_truncated);
    assert!(!report.invalid_facet_counts.contains_key("facet-64"));

    let status = service.semantic_library_status(&HOST).await.unwrap();
    assert_eq!(status.roots[0].invalid_facet_counts.len(), 64);
    assert!(status.roots[0].invalid_facet_counts_truncated);
}

#[tokio::test]
async fn enrolled_pdf_above_ordinary_limit_streams_only_when_capability_advertises_pdf_support() {
    use std::io::Write;

    let root = project_temp_dir("pdf-stream-root-");
    let pdf = root.path().join("synthetic.pdf");
    let mut file = std::fs::File::create(&pdf).unwrap();
    file.write_all(b"%PDF-1.7\nsynthetic marker\n").unwrap();
    file.set_len(65 * 1024 * 1024).unwrap();
    drop(file);
    std::fs::File::create(root.path().join("too-large.pdf"))
        .unwrap()
        .set_len(200 * 1024 * 1024 + 1)
        .unwrap();
    for runtime in [RuntimeKindDto::Tauri, RuntimeKindDto::BrowserServer] {
        let state = project_temp_dir("pdf-stream-state-");
        let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1993));
        let second_workspace_id = WorkspaceId::from(Uuid::from_u128(0x1994));
        let library = library(&state);
        let location = Location::from_native_path(root.path()).unwrap();
        let root_id = enrol(&library, workspace_id, location.clone());
        assert_eq!(enrol(&library, second_workspace_id, location), root_id);
        let service = FileManagerService::new(
            runtime,
            state.path().join("workspaces"),
            state.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));

        let report = service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await
            .unwrap();

        assert_eq!(report.ingested_occurrences, 2);
        assert_eq!(
            report
                .skipped_reason_counts
                .iter()
                .find(|count| count.reason == EligibilityReason::Oversized)
                .map(|count| count.count),
            Some(1),
            "the negotiated PDF ceiling excludes an over-limit source"
        );
    }
}

#[tokio::test]
async fn failed_media_is_not_counted_until_worker_completion_and_removed_on_deletion() {
    let root = project_temp_dir("media-count-root-");
    let image = root.path().join("photo.png");
    std::fs::write(&image, "conversion fails").unwrap();
    let state = project_temp_dir("media-count-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1904));
    let library = library_with_model(
        &state,
        ModelIdentity::embeddinggemma_2(
            128,
            GemmaMediaSelection {
                images: true,
                audio: true,
                video: true,
            },
        )
        .unwrap(),
    );
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FailingDocumentCapability {
        inner: FakeSemanticCapability::new(),
    }));
    let roots = || async {
        service
            .list_knowledge_roots(
                &HOST,
                fm_transport_dto::ListKnowledgeRootsRequestDto {
                    workspace_id: workspace_id.into_inner(),
                },
            )
            .await
            .unwrap()
    };
    assert_eq!(roots().await[0].confirmed_completed_sources, 0);
    let failed = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(failed.observed_files, 1);
    assert_eq!(failed.failed_occurrences, 1);
    assert_eq!(roots().await[0].indexed_sources, 1);
    assert_eq!(roots().await[0].confirmed_completed_sources, 0);
    std::fs::write(&image, "embeddable image").unwrap();
    let completed = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(completed.ingested_occurrences, 1);
    assert_eq!(roots().await[0].confirmed_completed_sources, 1);
    assert_eq!(
        crate::library_with_model(
            &state,
            ModelIdentity::embeddinggemma_2(
                128,
                GemmaMediaSelection {
                    images: true,
                    audio: true,
                    video: true,
                },
            )
            .unwrap()
        )
        .status(&HOST)
        .unwrap()
        .roots[0]
            .completed_occurrences_by_workspace[&workspace_id.into_inner()],
        1
    );
    std::fs::remove_file(&image).unwrap();
    service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(roots().await[0].confirmed_completed_sources, 0);
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_with_an_unchanged_size_and_time_is_not_read_again() {
    use std::os::unix::fs::PermissionsExt;

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    let root = project_temp_dir("stamp-root-");
    let file = root.path().join("stable.txt");
    std::fs::write(&file, "searchable semantic content").unwrap();
    let state = project_temp_dir("stamp-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1905));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));
    let reconcile = || async {
        let report = service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await;
        set_mode(&file, 0o644);
        report.unwrap()
    };

    let first = reconcile().await;
    assert_eq!(first.ingested_occurrences, 1);

    // Unreadable, but its size and time are the ones that were indexed: it is not even opened.
    set_mode(&file, 0o000);
    let unchanged = reconcile().await;
    assert_eq!(unchanged.unreadable_files, 0, "the file was not read");
    assert_eq!(unchanged.observed_files, 1);
    assert_eq!(unchanged.ingested_occurrences, 1);

    // Once the file changes size it is read (and here, fails to be) again.
    std::fs::write(&file, "searchable semantic content, now longer").unwrap();
    set_mode(&file, 0o000);
    let changed = reconcile().await;
    assert_eq!(changed.unreadable_files, 1, "a changed file is read again");
}

#[cfg(unix)]
#[tokio::test]
async fn unreadable_entries_keep_their_index_without_aborting_the_root() {
    use std::os::unix::fs::PermissionsExt;

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    let root = project_temp_dir("unreadable-root-");
    std::fs::create_dir_all(root.path().join("synced")).unwrap();
    std::fs::write(root.path().join("good.txt"), "searchable semantic content").unwrap();
    std::fs::write(root.path().join("placeholder.txt"), "cloud placeholder").unwrap();
    std::fs::write(root.path().join("synced/inner.txt"), "synced semantic note").unwrap();
    let state = project_temp_dir("unreadable-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1904));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));
    let indexed_occurrences = || async {
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences
    };

    let first = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(first.observed_files, 3);
    assert_eq!(indexed_occurrences().await, 3);

    // Edited since it was indexed, so it is read again (an unchanged file would not be).
    std::fs::write(
        root.path().join("placeholder.txt"),
        "cloud placeholder, edited",
    )
    .unwrap();
    set_mode(&root.path().join("placeholder.txt"), 0o000);
    set_mode(&root.path().join("synced"), 0o000);
    let second = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await;
    set_mode(&root.path().join("placeholder.txt"), 0o644);
    set_mode(&root.path().join("synced"), 0o755);
    let second = second.unwrap();

    assert_eq!(second.observed_files, 1);
    assert_eq!(second.unreadable_files, 1);
    assert_eq!(second.unreadable_directories, 1);
    assert_eq!(second.reconciliation_generation, 2);
    assert_eq!(
        indexed_occurrences().await,
        3,
        "unreadable entries keep their index"
    );

    std::fs::remove_file(root.path().join("placeholder.txt")).unwrap();
    let third = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(third.unreadable_files, 0);
    assert_eq!(
        indexed_occurrences().await,
        2,
        "a readable pass still prunes deletions"
    );

    set_mode(root.path(), 0o000);
    let unlisted_root = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await;
    set_mode(root.path(), 0o755);
    assert!(matches!(
        unlisted_root.unwrap_err(),
        SemanticIndexingError::Provider(_)
    ));
}

#[tokio::test]
async fn one_ocr_required_pdf_is_reported_without_aborting_reconciliation() {
    let root = project_temp_dir("ocr-required-root-");
    std::fs::write(
        root.path().join("searchable.txt"),
        "searchable semantic content",
    )
    .unwrap();
    std::fs::write(root.path().join("scanned.pdf"), "no text layer").unwrap();
    let state = project_temp_dir("ocr-required-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x192));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FailingDocumentCapability {
        inner: FakeSemanticCapability::new(),
    }));

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(report.ingested_occurrences, 1);
    assert_eq!(report.failed_occurrences, 0);
    assert_eq!(report.excluded_occurrences, 1);
    assert_eq!(
        report.exclusion_details,
        ["Add a searchable text layer with OCRmyPDF, then reindex the file."]
    );
    assert_eq!(
        report.ocr_required_files,
        [Location::from_native_path(&root.path().join("scanned.pdf")).unwrap()]
    );
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].ocr_required_files,
        report.ocr_required_files
    );
    assert_eq!(report.reconciliation_generation, 1);
}

#[tokio::test]
async fn ocr_scope_expansion_accepts_only_backend_reported_files() {
    let root = project_temp_dir("ocr-scopes-root-");
    let second_root = project_temp_dir("ocr-scopes-second-root-");
    for (name, content) in [
        ("one.pdf", "scan-one"),
        ("two.pdf", "scan-two"),
        ("three.pdf", "scan-three"),
    ] {
        std::fs::write(root.path().join(name), content).unwrap();
    }
    std::fs::write(second_root.path().join("four.pdf"), "scan-four").unwrap();
    let state = project_temp_dir("ocr-scopes-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1970));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let second_root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(second_root.path()).unwrap(),
    );
    let policy = Arc::new(OcrPolicyStore::load(state.path().join("ocr")));
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(RemediatingDocumentCapability::new()))
    .with_semantic_ocr_service(SemanticOcrService::load(
        state.path().join("ocr"),
        Arc::clone(&policy),
        Arc::new(AvailableOcrProbe),
    ));
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    let second_report = service
        .semantic_reconcile_enrolled_root(&HOST, second_root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(second_report.ocr_required_files.len(), 1);
    service.set_semantic_ocr_consent(true).await.unwrap();
    let targets = report
        .ocr_required_files
        .iter()
        .cloned()
        .map(|location| OcrRemediationTarget { root_id, location })
        .collect::<Vec<_>>();

    let one = service
        .start_semantic_ocr_remediation(OcrRemediationScope::File(targets[0].clone()))
        .unwrap();
    assert_eq!(one.total_files, 1);
    service.cancel_semantic_ocr_remediation(&one.id).unwrap();

    let selected = service
        .start_semantic_ocr_remediation(OcrRemediationScope::SelectedFiles(targets[..2].to_vec()))
        .unwrap();
    assert_eq!(selected.total_files, 2);
    service
        .cancel_semantic_ocr_remediation(&selected.id)
        .unwrap();

    let enrolled_root = service
        .start_semantic_ocr_remediation(OcrRemediationScope::Root(root_id))
        .unwrap();
    assert_eq!(enrolled_root.total_files, 3);
    service
        .cancel_semantic_ocr_remediation(&enrolled_root.id)
        .unwrap();

    let all = service
        .start_semantic_ocr_remediation(OcrRemediationScope::AllRequired)
        .unwrap();
    assert_eq!(all.total_files, 4);
    service.cancel_semantic_ocr_remediation(&all.id).unwrap();

    let outside = OcrRemediationTarget {
        root_id,
        location: Location::from_native_path(&root.path().join("not-reported.pdf")).unwrap(),
    };
    assert!(matches!(
        service.start_semantic_ocr_remediation(OcrRemediationScope::File(outside)),
        Err(SemanticOcrError::UnreportedTarget)
    ));
}

/// A platform whose trash moves files into a folder inside a temp root.
struct FolderTrashPlatform {
    folder: std::path::PathBuf,
}

impl fm_platform::PlatformAdapter for FolderTrashPlatform {
    fn capabilities(&self) -> fm_platform::PlatformCapabilities {
        fm_platform::PlatformCapabilities::TRASH
    }

    fn trash(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
        self.trash_with_restore_location(path).map(|_| ())
    }

    fn trash_with_restore_location(
        &self,
        path: &Path,
    ) -> Result<Option<std::path::PathBuf>, fm_platform::PlatformError> {
        let destination = self.folder.join(path.file_name().unwrap());
        std::fs::rename(path, &destination).map_err(|error| fm_platform::PlatformError::Io {
            message: error.to_string(),
        })?;
        Ok(Some(destination))
    }
}

fn scanned_pdf(pages: usize, marker: &str) -> Vec<u8> {
    use lopdf::{Document, Object, Stream, dictionary};

    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let mut kids = Vec::new();
    for page in 0..pages {
        let content = document.add_object(Stream::new(
            dictionary! {},
            format!("% {marker} {page}").into_bytes(),
        ));
        let id = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        });
        kids.push(Object::Reference(id));
    }
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => i64::try_from(pages).unwrap(),
            "Kids" => kids,
        }),
    );
    let catalog = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    document.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

struct ReplaceHarness {
    service: Arc<FileManagerService>,
    capability: Arc<RemediatingDocumentCapability>,
    target: OcrRemediationTarget,
    original: std::path::PathBuf,
    trash: std::path::PathBuf,
    _directories: [TempDir; 3],
}

impl ReplaceHarness {
    async fn new(source: &[u8], ocr_output: &[u8], replace: bool) -> Self {
        let root = project_temp_dir("ocr-replace-root-");
        let state = project_temp_dir("ocr-replace-state-");
        let trash = project_temp_dir("ocr-replace-trash-");
        let retention = state.path().join("retention");
        std::fs::create_dir_all(&retention).unwrap();
        let original = root.path().join("scan.pdf");
        std::fs::write(&original, source).unwrap();
        let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2860));
        let library = library(&state);
        let root_id = enrol(
            &library,
            workspace_id,
            Location::from_native_path(root.path()).unwrap(),
        );
        let capability = Arc::new(RemediatingDocumentCapability::retaining(
            retention.clone(),
            ocr_output.to_vec(),
        ));
        let service = Arc::new(
            FileManagerService::from_config(
                fm_application::ServiceConfig::new(
                    RuntimeKindDto::Tauri,
                    state.path().join("workspaces"),
                    state.path().join("settings"),
                )
                .events(fm_events::EventBus::default())
                .platform(Arc::new(FolderTrashPlatform {
                    folder: trash.path().to_owned(),
                })),
            )
            .with_semantic_library_service(library)
            .with_semantic_capability(capability.clone())
            .with_semantic_ocr_service(
                SemanticOcrService::load(
                    state.path().join("ocr"),
                    Arc::new(OcrPolicyStore::load(state.path().join("ocr"))),
                    Arc::new(AvailableOcrProbe),
                )
                .with_retention_directory(retention),
            ),
        );
        let report = service
            .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(report.ocr_required_files.len(), 1);
        service.set_semantic_ocr_consent(true).await.unwrap();
        if replace {
            service
                .set_semantic_ocr_replace_original(true)
                .await
                .unwrap();
        }
        let target = OcrRemediationTarget {
            root_id,
            location: report.ocr_required_files[0].clone(),
        };
        let trash_path = trash.path().to_owned();
        Self {
            service,
            capability,
            target,
            original,
            trash: trash_path,
            _directories: [root, state, trash],
        }
    }

    async fn remediate(&self) -> OcrRemediationJob {
        let job = self
            .service
            .start_semantic_ocr_remediation(OcrRemediationScope::File(self.target.clone()))
            .unwrap();
        let shutdown = CancellationToken::new();
        let runner = tokio::spawn(
            Arc::clone(&self.service).run_semantic_ocr_remediation_jobs(shutdown.clone()),
        );
        let finished = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let current = self
                    .service
                    .semantic_ocr_status()
                    .jobs
                    .into_iter()
                    .find(|candidate| candidate.id == job.id)
                    .unwrap();
                if current.state == OcrRemediationState::Completed {
                    return current;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("remediation completed");
        shutdown.cancel();
        runner.await.unwrap();
        finished
    }

    fn trashed(&self) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(&self.trash)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }
}

/// Real-flow check: `PROCYON_OCR_REPLACE_TEST_DIR` names a scratch directory
/// holding COPIES of PDFs (never user originals). Needs OCRmyPDF and, for the
/// OS trash, macOS. Run with `cargo test -p fm-application --test
/// semantic_indexing -- --ignored real_ocrmypdf`.
#[cfg(target_os = "macos")]
#[ignore = "needs OCRmyPDF and a scratch directory of PDF copies"]
#[tokio::test]
async fn real_ocrmypdf_replaces_scanned_pdf_copies() {
    let scratch = std::path::PathBuf::from(
        std::env::var("PROCYON_OCR_REPLACE_TEST_DIR").expect("scratch directory"),
    );
    let root = scratch.join("docs");
    let before = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            (path.clone(), std::fs::read(&path).unwrap())
        })
        .collect::<Vec<_>>();
    let state = project_temp_dir("ocr-real-state-");
    let retention = state.path().join("retention");
    std::fs::create_dir_all(&retention).unwrap();
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2861));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(&root).unwrap(),
    );
    let capability = Arc::new(RemediatingDocumentCapability::real(
        retention.clone(),
        std::path::PathBuf::from("/opt/homebrew/bin/ocrmypdf"),
    ));
    let service = Arc::new(
        FileManagerService::from_config(
            fm_application::ServiceConfig::new(
                RuntimeKindDto::Tauri,
                state.path().join("workspaces"),
                state.path().join("settings"),
            )
            .events(fm_events::EventBus::default())
            .platform(Arc::new(fm_platform_macos::MacosPlatformAdapter::new())),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(capability)
        .with_semantic_ocr_service(
            SemanticOcrService::load(
                state.path().join("ocr"),
                Arc::new(OcrPolicyStore::load(state.path().join("ocr"))),
                Arc::new(AvailableOcrProbe),
            )
            .with_retention_directory(retention),
        ),
    );
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    println!("reported as needing OCR: {:#?}", report.ocr_required_files);
    service.set_semantic_ocr_consent(true).await.unwrap();
    service
        .set_semantic_ocr_replace_original(true)
        .await
        .unwrap();
    let job = service
        .start_semantic_ocr_remediation(OcrRemediationScope::AllRequired)
        .unwrap();
    let shutdown = CancellationToken::new();
    let runner =
        tokio::spawn(Arc::clone(&service).run_semantic_ocr_remediation_jobs(shutdown.clone()));
    let finished = tokio::time::timeout(Duration::from_secs(1500), async {
        loop {
            let current = service
                .semantic_ocr_status()
                .jobs
                .into_iter()
                .find(|candidate| candidate.id == job.id)
                .unwrap();
            if current.state != OcrRemediationState::Queued
                && current.state != OcrRemediationState::Running
            {
                return current;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("remediation finished");
    shutdown.cancel();
    runner.await.unwrap();
    for file in &finished.files {
        println!(
            "{} => {:?} / {:?}",
            file.location.uri, file.outcome, file.replacement
        );
    }
    for (path, original) in &before {
        let now = std::fs::read(path).unwrap();
        println!("{}: replaced={}", path.display(), &now != original);
    }
    assert!(
        finished
            .files
            .iter()
            .all(|file| file.replacement == Some(OcrReplacementOutcome::Replaced)),
        "{:#?}",
        finished.files
    );
}

#[tokio::test]
async fn opted_in_ocr_replaces_a_local_pdf_and_trashes_the_original() {
    let source = scanned_pdf(2, "scan-marker");
    let ocr = scanned_pdf(2, "ocr-text-layer");
    let harness = ReplaceHarness::new(&source, &ocr, true).await;

    let job = harness.remediate().await;

    assert_eq!(job.files[0].outcome, OcrRemediationOutcome::Succeeded);
    assert_eq!(
        job.files[0].replacement,
        Some(OcrReplacementOutcome::Replaced)
    );
    assert_eq!(std::fs::read(&harness.original).unwrap(), ocr);
    let trashed = harness.trashed();
    assert_eq!(trashed.len(), 1);
    assert_eq!(std::fs::read(&trashed[0]).unwrap(), source);
    // The replaced file was re-ingested once more, without another OCR run.
    assert!(
        harness
            .capability
            .ingested_titles
            .lock()
            .unwrap()
            .iter()
            .filter(|title| title.as_str() == "scan.pdf")
            .count()
            >= 2
    );
}

#[tokio::test]
async fn ocr_without_the_opt_in_never_touches_the_original() {
    let source = scanned_pdf(2, "scan-marker");
    let harness = ReplaceHarness::new(&source, &scanned_pdf(2, "ocr"), false).await;

    let job = harness.remediate().await;

    assert_eq!(job.files[0].outcome, OcrRemediationOutcome::Succeeded);
    assert_eq!(job.files[0].replacement, None);
    assert_eq!(std::fs::read(&harness.original).unwrap(), source);
    assert!(harness.trashed().is_empty());
}

#[tokio::test]
async fn a_page_count_mismatch_is_reported_and_the_original_is_kept() {
    let source = scanned_pdf(2, "scan-marker");
    let harness = ReplaceHarness::new(&source, &scanned_pdf(5, "ocr"), true).await;

    let job = harness.remediate().await;

    assert_eq!(job.files[0].outcome, OcrRemediationOutcome::Succeeded);
    assert_eq!(
        job.files[0].replacement,
        Some(OcrReplacementOutcome::Kept {
            reason: OcrReplacementSkip::PageCountMismatch {
                original_pages: 2,
                output_pages: 5
            }
        })
    );
    assert_eq!(std::fs::read(&harness.original).unwrap(), source);
    assert!(harness.trashed().is_empty());
}

#[tokio::test]
async fn replace_original_opt_in_requires_consent_and_restarts_the_worker() {
    let state = project_temp_dir("ocr-replace-optin-state-");
    let capability = Arc::new(RemediatingDocumentCapability::new());
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_capability(capability.clone())
    .with_semantic_ocr_service(SemanticOcrService::load(
        state.path().join("ocr"),
        Arc::new(OcrPolicyStore::load(state.path().join("ocr"))),
        Arc::new(AvailableOcrProbe),
    ));
    assert!(!service.semantic_ocr_status().replace_original);
    assert!(matches!(
        service.set_semantic_ocr_replace_original(true).await,
        Err(SemanticOcrError::Disabled)
    ));

    service.set_semantic_ocr_consent(true).await.unwrap();
    let restarts = capability.restart_count.load(Ordering::Acquire);
    let status = service
        .set_semantic_ocr_replace_original(true)
        .await
        .unwrap();
    assert!(status.replace_original);
    assert_eq!(
        capability.restart_count.load(Ordering::Acquire),
        restarts + 1
    );
    // Unchanged value neither restarts nor errors.
    service
        .set_semantic_ocr_replace_original(true)
        .await
        .unwrap();
    assert_eq!(
        capability.restart_count.load(Ordering::Acquire),
        restarts + 1
    );

    let status = service.set_semantic_ocr_consent(false).await.unwrap();
    assert!(!status.replace_original);
}

#[tokio::test]
async fn allowing_ocr_queues_every_reported_scan_when_the_host_enables_automatic_ocr() {
    let root = project_temp_dir("ocr-automatic-root-");
    for (name, content) in [("one.pdf", "scan-one"), ("two.pdf", "scan-two")] {
        std::fs::write(root.path().join(name), content).unwrap();
    }
    let state = project_temp_dir("ocr-automatic-state-");
    let library = library(&state);
    let root_id = enrol(
        &library,
        WorkspaceId::from(Uuid::from_u128(0x1972)),
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = Arc::new(RemediatingDocumentCapability::new());
    let policy = Arc::new(OcrPolicyStore::load(state.path().join("ocr")));
    let service = Arc::new(
        FileManagerService::new(
            RuntimeKindDto::Tauri,
            state.path().join("workspaces"),
            state.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(capability.clone())
        .with_semantic_ocr_service(SemanticOcrService::load(
            state.path().join("ocr"),
            policy,
            Arc::new(AvailableOcrProbe),
        )),
    );
    service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    service.enable_automatic_semantic_ocr();

    let status = service.set_semantic_ocr_consent(true).await.unwrap();

    assert_eq!(status.jobs.len(), 1);
    assert_eq!(status.jobs[0].total_files, 2);
    let shutdown = CancellationToken::new();
    let runner =
        tokio::spawn(Arc::clone(&service).run_semantic_ocr_remediation_jobs(shutdown.clone()));
    tokio::time::timeout(Duration::from_secs(2), async {
        while service.semantic_ocr_status().jobs[0].state != OcrRemediationState::Completed {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("automatic remediation completed");
    shutdown.cancel();
    runner.await.unwrap();
    assert_eq!(capability.remediated_contents.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn successful_ocr_reingests_only_selected_files_and_updates_reported_state() {
    let root = project_temp_dir("ocr-remediation-root-");
    for (name, content) in [
        ("one.pdf", "scan-one"),
        ("two.pdf", "scan-two"),
        ("three.pdf", "scan-three"),
    ] {
        std::fs::write(root.path().join(name), content).unwrap();
    }

    let state = project_temp_dir("ocr-remediation-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1971));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = Arc::new(RemediatingDocumentCapability::new());
    let policy = Arc::new(OcrPolicyStore::load(state.path().join("ocr")));
    let service = Arc::new(
        FileManagerService::new(
            RuntimeKindDto::Tauri,
            state.path().join("workspaces"),
            state.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(capability.clone())
        .with_semantic_ocr_service(SemanticOcrService::load(
            state.path().join("ocr"),
            policy,
            Arc::new(AvailableOcrProbe),
        )),
    );
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.ocr_required_files.len(), 3);

    service.set_semantic_ocr_consent(true).await.unwrap();
    assert_eq!(capability.restart_count.load(Ordering::Acquire), 1);
    service.set_semantic_ocr_consent(true).await.unwrap();
    assert_eq!(capability.restart_count.load(Ordering::Acquire), 1);
    let selected = report
        .ocr_required_files
        .iter()
        .filter(|location| location.uri.ends_with("/one.pdf") || location.uri.ends_with("/two.pdf"))
        .cloned()
        .map(|location| OcrRemediationTarget { root_id, location })
        .collect::<Vec<_>>();
    let job = service
        .start_semantic_ocr_remediation(OcrRemediationScope::SelectedFiles(selected.clone()))
        .unwrap();

    let shutdown = CancellationToken::new();
    let runner =
        tokio::spawn(Arc::clone(&service).run_semantic_ocr_remediation_jobs(shutdown.clone()));
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let state = service
                .semantic_ocr_status()
                .jobs
                .into_iter()
                .find(|candidate| candidate.id == job.id)
                .unwrap()
                .state;
            if state == OcrRemediationState::Completed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("remediation completed");
    shutdown.cancel();
    runner.await.unwrap();

    let remediated = capability.remediated_contents.lock().unwrap().clone();
    assert_eq!(remediated.len(), 2);
    assert!(
        capability
            .ingested_titles
            .lock()
            .unwrap()
            .iter()
            .any(|title| title == "one.pdf")
    );
    assert!(remediated.contains(&b"scan-one".to_vec()));
    assert!(remediated.contains(&b"scan-two".to_vec()));
    assert!(!remediated.contains(&b"scan-three".to_vec()));
    assert_eq!(
        service.semantic_ocr_status().reported_files,
        [OcrRemediationTarget {
            root_id,
            location: Location::from_native_path(&root.path().join("three.pdf")).unwrap(),
        }]
    );

    service.set_semantic_ocr_consent(false).await.unwrap();
    assert_eq!(capability.restart_count.load(Ordering::Acquire), 2);
}

#[tokio::test]
async fn cancelling_running_ocr_stops_worker_ingestion_and_persists_cancelled_state() {
    let root = project_temp_dir("ocr-cancel-root-");
    std::fs::write(root.path().join("scan.pdf"), "scan-pending").unwrap();
    let state = project_temp_dir("ocr-cancel-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1972));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = Arc::new(RemediatingDocumentCapability::pending());
    let policy = Arc::new(OcrPolicyStore::load(state.path().join("ocr")));
    let service = Arc::new(
        FileManagerService::new(
            RuntimeKindDto::Tauri,
            state.path().join("workspaces"),
            state.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_semantic_capability(capability.clone())
        .with_semantic_ocr_service(SemanticOcrService::load(
            state.path().join("ocr"),
            policy,
            Arc::new(AvailableOcrProbe),
        )),
    );
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    service.set_semantic_ocr_consent(true).await.unwrap();
    let job = service
        .start_semantic_ocr_remediation(OcrRemediationScope::File(OcrRemediationTarget {
            root_id,
            location: report.ocr_required_files[0].clone(),
        }))
        .unwrap();
    let shutdown = CancellationToken::new();
    let runner =
        tokio::spawn(Arc::clone(&service).run_semantic_ocr_remediation_jobs(shutdown.clone()));
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if !capability.remediated_contents.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("job started");

    assert_eq!(
        service
            .list_knowledge_roots(
                &HOST,
                fm_transport_dto::ListKnowledgeRootsRequestDto {
                    workspace_id: workspace_id.into_inner(),
                },
            )
            .await
            .unwrap()[0]
            .confirmed_completed_sources,
        0,
        "pending ingestion must not count as indexed"
    );
    service.cancel_semantic_ocr_remediation(&job.id).unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if capability.cancel_count.load(Ordering::Acquire) > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("worker cancellation propagated");
    assert_eq!(
        service
            .semantic_ocr_status()
            .jobs
            .into_iter()
            .find(|candidate| candidate.id == job.id)
            .unwrap()
            .state,
        OcrRemediationState::Cancelled
    );
    assert_eq!(
        service
            .list_knowledge_roots(
                &HOST,
                fm_transport_dto::ListKnowledgeRootsRequestDto {
                    workspace_id: workspace_id.into_inner(),
                },
            )
            .await
            .unwrap()[0]
            .confirmed_completed_sources,
        0
    );
    shutdown.cancel();
    runner.await.unwrap();
}

/// Records the media type of every buffered ingestion before delegating.
struct MediaRecordingCapability {
    inner: FakeSemanticCapability,
    ingested: Mutex<Vec<(String, Vec<u8>)>>,
    metadata: Mutex<Vec<std::collections::BTreeMap<String, String>>>,
}

#[async_trait]
impl SemanticCapability for MediaRecordingCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.inner.health().await
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        self.ingested
            .lock()
            .unwrap()
            .push((ingestion.media_type.clone(), ingestion.content.clone()));
        self.metadata
            .lock()
            .unwrap()
            .push(ingestion.metadata.clone());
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
}

#[tokio::test]
async fn json_lines_files_are_eligible_and_reindexed_as_ndjson_after_a_change() {
    let root = project_temp_dir("jsonl-root-");
    std::fs::write(
        root.path().join("feed.jsonl"),
        "{\"title\":\"Dam breach\",\"text\":\"floods\",\"channel\":\"News\"}\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("export.ndjson"),
        "{\"text\":\"harvest\"}\n",
    )
    .unwrap();
    std::fs::write(root.path().join("data.json"), "{\"text\":\"plain json\"}").unwrap();
    let state = project_temp_dir("jsonl-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2831));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = Arc::new(MediaRecordingCapability {
        inner: FakeSemanticCapability::new(),
        ingested: Mutex::new(Vec::new()),
        metadata: Mutex::new(Vec::new()),
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone());

    let first = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(first.observed_files, 3);
    assert!(
        !first
            .skipped_reason_counts
            .iter()
            .any(|count| count.reason == EligibilityReason::UnsupportedMime)
    );
    let mut media = capability
        .ingested
        .lock()
        .unwrap()
        .iter()
        .map(|(media, _)| media.clone())
        .collect::<Vec<_>>();
    media.sort();
    assert_eq!(
        media,
        [
            "application/json",
            "application/x-ndjson",
            "application/x-ndjson"
        ]
    );

    std::fs::write(
        root.path().join("feed.jsonl"),
        "{\"title\":\"Dam breach\",\"text\":\"floods\",\"channel\":\"News\"}\n{\"text\":\"new record\"}\n",
    )
    .unwrap();
    let second = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(second.observed_files, 3);
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences,
        3,
        "a changed file replaces, never duplicates, its occurrence"
    );
    assert!(
        capability
            .ingested
            .lock()
            .unwrap()
            .iter()
            .any(|(media, content)| media == "application/x-ndjson"
                && String::from_utf8_lossy(content).contains("new record"))
    );
}

/// Records every buffered ingestion (window) before delegating.
struct WindowRecordingCapability {
    inner: FakeSemanticCapability,
    windows: Mutex<Vec<RecordedWindow>>,
    /// Cancelled as soon as the first window arrives.
    cancel_on_first: Mutex<Option<CancellationToken>>,
}

struct RecordedWindow {
    document_id: String,
    metadata: BTreeMap<String, String>,
    length: usize,
    lines: u64,
    content: Option<Vec<u8>>,
}

impl WindowRecordingCapability {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeSemanticCapability::new(),
            windows: Mutex::new(Vec::new()),
            cancel_on_first: Mutex::new(None),
        })
    }

    /// Windows of the most recent ingestion pass, in feed order.
    fn take(&self) -> Vec<RecordedWindow> {
        std::mem::take(&mut *self.windows.lock().unwrap())
    }
}

#[async_trait]
impl SemanticCapability for WindowRecordingCapability {
    async fn health(&self) -> Result<SemanticHealth, SemanticError> {
        self.inner.health().await
    }

    async fn ingest(&self, ingestion: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
        assert_eq!(ingestion.media_type, "application/x-ndjson");
        if let Some(token) = self.cancel_on_first.lock().unwrap().take() {
            token.cancel();
        }
        self.windows.lock().unwrap().push(RecordedWindow {
            document_id: ingestion.document_id.as_str().to_owned(),
            metadata: ingestion.metadata.clone(),
            length: ingestion.content.len(),
            lines: ingestion
                .content
                .iter()
                .filter(|byte| **byte == b'\n')
                .count() as u64,
            content: (ingestion.content.len() <= 1 << 20).then(|| ingestion.content.clone()),
        });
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
}

/// Asserts that `windows` tile `source` exactly: contiguous, in order, each
/// carrying its true first line and byte offset and the same window count.
fn assert_windows_tile(windows: &[RecordedWindow], source: &[u8]) {
    assert!(!windows.is_empty());
    let count = windows.len().to_string();
    let mut offset = 0_u64;
    let mut line = 1_u64;
    let mut ids = std::collections::BTreeSet::new();
    for (index, window) in windows.iter().enumerate() {
        assert_eq!(window.metadata["jsonl_windows"], count);
        assert_eq!(window.metadata["jsonl_window"], index.to_string());
        assert_eq!(window.metadata["jsonl_byte_offset"], offset.to_string());
        assert_eq!(window.metadata["jsonl_line"], line.to_string());
        assert!(window.metadata["occurrence_id"].ends_with(&format!("#w{index}")));
        assert!(
            window.metadata["jsonl_set"]
                .ends_with(&format!("@{}", window.metadata["workspace_id"]))
        );
        assert!(
            ids.insert(window.document_id.clone()),
            "document ids are unique"
        );
        assert!(window.document_id.ends_with(&format!("-w{index}")));
        if let Some(content) = &window.content {
            assert_eq!(
                content.as_slice(),
                &source[offset as usize..offset as usize + window.length]
            );
        }
        line += window.lines;
        offset += window.length as u64;
    }
    assert_eq!(offset, source.len() as u64);
}

fn jsonl_records(count: u32, padding: usize) -> Vec<u8> {
    (1..=count)
        .map(|index| {
            format!(
                "{{\"title\":\"Story {index}\",\"text\":\"Body {index} {}\"}}\n",
                "x".repeat(padding)
            )
        })
        .collect::<String>()
        .into_bytes()
}

#[tokio::test]
async fn json_lines_beyond_the_library_per_document_limit_are_windowed_replaced_and_pruned() {
    let root = project_temp_dir("jsonl-window-root-");
    let feed = jsonl_records(400, 60);
    std::fs::write(root.path().join("feed.jsonl"), &feed).unwrap();
    let state = project_temp_dir("jsonl-window-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2832));
    // The library refuses any other document above 4 KiB; the feed is ~40 KiB.
    let library = library_with_budgets(
        &state,
        ModelIdentity::new("fixture-model", "revision-1", 384, "fixture-space").unwrap(),
        ResourceBudgets {
            max_source_bytes_per_document: 4 * 1024,
            ..ResourceBudgets::default()
        },
    );
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = WindowRecordingCapability::new();
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone())
    .with_semantic_jsonl_windows(8 * 1024, 150);

    let first = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        (
            first.observed_files,
            first.ingested_occurrences,
            first.failed_occurrences
        ),
        (1, 1, 0)
    );
    assert!(
        !first
            .skipped_reason_counts
            .iter()
            .any(|count| count.reason == EligibilityReason::Oversized),
        "{:?}",
        first.skipped_reason_counts
    );
    let windows = capability.take();
    assert!(windows.len() >= 3, "{} windows", windows.len());
    assert_windows_tile(&windows, &feed);
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences,
        1
    );

    // A shorter edit re-windows from scratch; every window of the new version
    // announces the new, smaller count so the worker can prune the rest.
    let shorter = jsonl_records(120, 60);
    std::fs::write(root.path().join("feed.jsonl"), &shorter).unwrap();
    let second = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        (
            second.observed_files,
            second.ingested_occurrences,
            second.failed_occurrences
        ),
        (1, 1, 0)
    );
    let replaced = capability.take();
    assert!(replaced.len() < windows.len());
    assert_windows_tile(&replaced, &shorter);
    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences,
        1
    );
}

#[tokio::test]
async fn json_lines_larger_than_the_buffered_source_limit_are_fully_streamed() {
    let root = project_temp_dir("jsonl-big-root-");
    // 33 records of ~2 MiB each (mostly an inline image) = ~66 MiB, above the
    // 64 MiB buffered-document limit that every other text format obeys.
    let blob = "QUJD".repeat(512 * 1024);
    let mut source = Vec::new();
    for index in 1..=33 {
        source.extend_from_slice(
            format!("{{\"title\":\"Photo {index}\",\"text\":\"Caption {index}\",\"image\":\"{blob}\"}}\n")
                .as_bytes(),
        );
    }
    assert!(source.len() as u64 > 64 * 1024 * 1024);
    std::fs::write(root.path().join("photos.ndjson"), &source).unwrap();
    let state = project_temp_dir("jsonl-big-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2833));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = WindowRecordingCapability::new();
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone());

    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        (
            report.observed_files,
            report.ingested_occurrences,
            report.failed_occurrences
        ),
        (1, 1, 0),
        "{report:?}"
    );
    assert!(
        !report
            .skipped_reason_counts
            .iter()
            .any(|count| count.reason == EligibilityReason::Oversized)
    );
    let windows = capability.take();
    // Every window is far below the buffered limit and the windows tile the file.
    assert!(windows.len() >= 16, "{} windows", windows.len());
    assert!(
        windows
            .iter()
            .all(|window| window.length <= 6 * 1024 * 1024)
    );
    assert_windows_tile(&windows, &source);
}

#[tokio::test]
async fn json_lines_windowing_stops_when_cancelled_between_windows() {
    let root = project_temp_dir("jsonl-cancel-root-");
    let feed = jsonl_records(300, 60);
    std::fs::write(root.path().join("feed.jsonl"), &feed).unwrap();
    let state = project_temp_dir("jsonl-cancel-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2834));
    let library = library(&state);
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let capability = WindowRecordingCapability::new();
    let cancellation = CancellationToken::new();
    *capability.cancel_on_first.lock().unwrap() = Some(cancellation.clone());
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone())
    .with_semantic_jsonl_windows(4 * 1024, 50);

    let result = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, cancellation)
        .await;
    assert!(
        matches!(result, Err(SemanticIndexingError::Cancelled)),
        "{result:?}"
    );
    assert_eq!(
        capability.take().len(),
        1,
        "no window is fed after cancellation"
    );
}

struct RecordingThemes {
    scopes: Mutex<Vec<fm_semantic_worker::corpus_theme_storage::CorpusScope>>,
    outcome: fn() -> Result<
        fm_semantic_worker::corpus_themes::CorpusThemes,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    >,
}

#[async_trait]
impl fm_application::corpus_themes::CorpusThemeCapability for RecordingThemes {
    async fn status(
        &self,
        scope: fm_semantic_worker::corpus_theme_storage::CorpusScope,
    ) -> Result<
        fm_semantic_worker::corpus_themes::CorpusThemeStatus,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    > {
        self.scopes.lock().unwrap().push(scope);
        Ok(fm_semantic_worker::corpus_themes::CorpusThemeStatus {
            index_revision: "revision-1".into(),
            document_count: 1,
            chunk_count: 3,
            model_id: "fixture-model".into(),
            profile_too_weak: false,
        })
    }

    async fn analyze(
        &self,
        _scope: fm_semantic_worker::corpus_theme_storage::CorpusScope,
        _config: fm_semantic_worker::corpus_themes::CorpusThemeConfig,
        _cancellation: &CancellationToken,
    ) -> Result<
        fm_semantic_worker::corpus_themes::CorpusThemes,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    > {
        (self.outcome)()
    }

    async fn theme_sources(
        &self,
        scope: fm_semantic_worker::corpus_theme_storage::CorpusScope,
        _theme: Option<u32>,
        fingerprint: String,
        _limit: usize,
        _cancellation: &CancellationToken,
    ) -> Result<
        fm_semantic_worker::corpus_themes::ThemeSources,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    > {
        if fingerprint != "current" {
            return Err(fm_semantic_worker::corpus_themes::CorpusThemeError::ThemesStale.into());
        }
        let source_ids = scope.source_ids.clone();
        self.scopes.lock().unwrap().push(scope);
        Ok(fm_semantic_worker::corpus_themes::ThemeSources {
            source_ids,
            truncated: false,
        })
    }
}

fn weak_profile() -> Result<
    fm_semantic_worker::corpus_themes::CorpusThemes,
    fm_application::corpus_themes::CorpusThemeCapabilityError,
> {
    Err(
        fm_semantic_worker::corpus_themes::CorpusThemeError::ProfileTooWeak {
            model_id: "fixture-model".into(),
        }
        .into(),
    )
}

fn entire_library_scope(workspace_id: Uuid) -> fm_transport_dto::RagScopeDto {
    fm_transport_dto::RagScopeDto {
        kind: fm_transport_dto::RagScopeKindDto::EntireLibrary,
        workspace_id,
        label: "Library".into(),
        selected_files: Vec::new(),
        folder: None,
        semantic_source_ids: Vec::new(),
        enrolled_root_ids: Vec::new(),
    }
}

#[tokio::test]
async fn invalid_theme_facet_filters_are_invalid_requests_before_any_capability_call() {
    let state = project_temp_dir("themes-invalid-facets-state-");
    let out = project_temp_dir("themes-invalid-facets-out-");
    let library = library(&state);
    let themes = Arc::new(ReadyThemes {
        scopes: Mutex::new(Vec::new()),
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()))
    .with_corpus_theme_capability(themes.clone());
    let scope = entire_library_scope(Uuid::from_u128(0x1910));
    let invalid_facets = || {
        vec![fm_transport_dto::FacetFilterDto {
            key: String::new(),
            op: fm_transport_dto::FacetFilterOpDto::Eq,
            value: fm_transport_dto::FacetFilterValueDto::Text("news".into()),
        }]
    };
    let assert_invalid = |result: Result<(), fm_application::ApplicationError>| {
        assert!(
            matches!(
                result,
                Err(fm_application::ApplicationError::InvalidRequest(_))
            ),
            "{result:?}"
        );
    };

    assert_invalid(
        service
            .get_corpus_theme_status(
                &HOST,
                fm_transport_dto::GetCorpusThemeStatusRequestDto {
                    scope: scope.clone(),
                    facets: invalid_facets(),
                },
            )
            .await
            .map(|_| ()),
    );
    assert_invalid(
        service
            .analyze_corpus_themes(
                &HOST,
                fm_transport_dto::AnalyzeCorpusThemesRequestDto {
                    scope: scope.clone(),
                    max_themes: None,
                    facets: invalid_facets(),
                },
            )
            .await
            .map(|_| ()),
    );
    assert_invalid(
        service
            .get_corpus_theme_sources(
                &HOST,
                fm_transport_dto::GetCorpusThemeSourcesRequestDto {
                    scope: scope.clone(),
                    theme: Some(0),
                    fingerprint: "current".into(),
                    facets: invalid_facets(),
                },
            )
            .await
            .map(|_| ()),
    );
    assert_invalid(
        service
            .export_corpus_themes(
                &HOST,
                fm_transport_dto::ExportCorpusThemesRequestDto {
                    scope: scope.clone(),
                    format: fm_transport_dto::CorpusThemeExportFormatDto::Markdown,
                    destination: Location::from_native_path(&out.path().join("invalid.md"))
                        .unwrap()
                        .into(),
                    overwrite: false,
                    themes: Vec::new(),
                    labels: Vec::new(),
                    include_passages: false,
                    include_documents: false,
                    base_uri: None,
                    facets: invalid_facets(),
                },
            )
            .await
            .map(|_| ()),
    );
    assert_invalid(
        service
            .analyze_vocabulary_themes(
                &HOST,
                fm_transport_dto::AnalyzeVocabularyThemesRequestDto {
                    background_labelling: false,
                    scope,
                    vocabulary_id: "topics".into(),
                    min_confidence: None,
                    facets: invalid_facets(),
                },
            )
            .await
            .map(|_| ()),
    );

    assert!(themes.scopes.lock().unwrap().is_empty());
    assert!(!out.path().join("invalid.md").exists());
}

#[tokio::test]
async fn corpus_themes_receive_only_the_reauthorized_sources_of_the_scope() {
    let source_root = project_temp_dir("themes-source-");
    std::fs::write(source_root.path().join("one.txt"), "First document.").unwrap();
    std::fs::write(source_root.path().join("two.txt"), "Second document.").unwrap();
    let state = project_temp_dir("themes-state-");
    let library = library(&state);
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1910));
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(source_root.path()).unwrap(),
    );
    let recorder = Arc::new(RecordingThemes {
        scopes: Mutex::new(Vec::new()),
        outcome: weak_profile,
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()))
    .with_corpus_theme_capability(recorder.clone());
    let report = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.ingested_occurrences, 2);

    let status = service
        .get_corpus_theme_status(
            &HOST,
            fm_transport_dto::GetCorpusThemeStatusRequestDto {
                scope: entire_library_scope(workspace_id.into()),
                facets: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(status.index_revision, "revision-1");
    {
        let scopes = recorder.scopes.lock().unwrap();
        assert_eq!(scopes.len(), 1);
        assert_eq!(scopes[0].source_ids.len(), 2, "both enrolled files");
    }

    // The compact profile yields a typed outcome rather than an error.
    let response = service
        .analyze_corpus_themes(
            &HOST,
            fm_transport_dto::AnalyzeCorpusThemesRequestDto {
                scope: entire_library_scope(workspace_id.into()),
                max_themes: None,
                facets: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        response.outcome,
        fm_transport_dto::CorpusThemeOutcomeDto::ProfileTooWeak
    );
    assert!(response.themes.is_none());

    // A folder outside every enrolled root is refused before the worker is asked.
    let outside = project_temp_dir("themes-outside-");
    let mut folder_scope = entire_library_scope(workspace_id.into());
    folder_scope.kind = fm_transport_dto::RagScopeKindDto::CurrentFolder;
    folder_scope.folder = Some(Location::from_native_path(outside.path()).unwrap().into());
    let calls_before = recorder.scopes.lock().unwrap().len();
    assert!(
        service
            .get_corpus_theme_status(
                &HOST,
                fm_transport_dto::GetCorpusThemeStatusRequestDto {
                    scope: folder_scope,
                    facets: Vec::new(),
                },
            )
            .await
            .is_err()
    );
    assert_eq!(recorder.scopes.lock().unwrap().len(), calls_before);

    // Out-of-range limits are rejected.
    assert!(
        service
            .analyze_corpus_themes(
                &HOST,
                fm_transport_dto::AnalyzeCorpusThemesRequestDto {
                    scope: entire_library_scope(workspace_id.into()),
                    max_themes: Some(1),
                    facets: Vec::new(),
                },
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn theme_sources_are_limited_to_the_reauthorized_scope_and_stale_themes_are_rejected() {
    let source_root = project_temp_dir("theme-sources-source-");
    std::fs::write(source_root.path().join("one.txt"), "First document.").unwrap();
    let state = project_temp_dir("theme-sources-state-");
    let library = library(&state);
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1910));
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(source_root.path()).unwrap(),
    );
    let recorder = Arc::new(RecordingThemes {
        scopes: Mutex::new(Vec::new()),
        outcome: weak_profile,
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()))
    .with_corpus_theme_capability(recorder.clone());
    service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();

    let sources = service
        .get_corpus_theme_sources(
            &HOST,
            fm_transport_dto::GetCorpusThemeSourcesRequestDto {
                scope: entire_library_scope(workspace_id.into()),
                theme: Some(0),
                fingerprint: "current".into(),
                facets: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(sources.source_ids.len(), 1, "only the enrolled file");
    assert_eq!(
        recorder.scopes.lock().unwrap()[0].source_ids,
        sources.source_ids
    );

    let stale = service
        .get_corpus_theme_sources(
            &HOST,
            fm_transport_dto::GetCorpusThemeSourcesRequestDto {
                scope: entire_library_scope(workspace_id.into()),
                theme: None,
                fingerprint: "old".into(),
                facets: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(
        stale,
        fm_application::ApplicationError::Rejected(ref rejection)
            if rejection.reason == "corpusThemesStale"
    ));
}

#[tokio::test]
async fn corpus_themes_are_unavailable_without_a_worker_capability() {
    let source_root = project_temp_dir("themes-unavailable-source-");
    std::fs::write(source_root.path().join("one.txt"), "First document.").unwrap();
    let state = project_temp_dir("themes-unavailable-");
    let library = library(&state);
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1910));
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(source_root.path()).unwrap(),
    );
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()));
    service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    let error = service
        .get_corpus_theme_status(
            &HOST,
            fm_transport_dto::GetCorpusThemeStatusRequestDto {
                scope: entire_library_scope(workspace_id.into()),
                facets: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        fm_application::ApplicationError::ProviderUnavailable
    ));
}

/// Serves one fixed, ready analysis and records the scope it was asked to analyse.
struct ReadyThemes {
    scopes: Mutex<Vec<fm_semantic_worker::corpus_theme_storage::CorpusScope>>,
}

fn ready_analysis() -> fm_semantic_worker::corpus_themes::CorpusThemes {
    use fm_semantic_worker::corpus_themes as worker;
    let passage = worker::ThemePassage {
        chunk_id: "chunk-1".into(),
        document_id: "document-1".into(),
        source_id: "source-1".into(),
        source_position: 0,
        section_path: vec!["Intro".into()],
        provenance: String::new(),
        excerpt: "Secret document sentence.".into(),
        distance: 0.0,
    };
    worker::CorpusThemes {
        algorithm_version: "v1".into(),
        model_tag: "fixture-model".into(),
        index_revision: "revision-1".into(),
        fingerprint: "fingerprint-1".into(),
        chunk_count: 4,
        document_count: 1,
        sampled: false,
        fitted_chunks: 4,
        themes: vec![worker::Theme {
            id: 0,
            chunk_count: 4,
            document_count: 1,
            share: 1.0,
            keywords: vec![
                worker::ThemeKeyword {
                    term: "adolescence".into(),
                    score: 1.0,
                },
                worker::ThemeKeyword {
                    term: "delinquency".into(),
                    score: 0.5,
                },
            ],
            passages: vec![passage],
            concepts: Vec::new(),
        }],
        no_theme: worker::NoTheme {
            chunk_count: 0,
            document_count: 0,
            share: 0.0,
            passages: Vec::new(),
        },
        document_mixtures: Vec::new(),
        mixtures_truncated: false,
        map_points: Vec::new(),
        map_sampled: false,
        response_truncated: false,
        map_points_truncated: false,
        centroids_recomputed: 0,
        centroids_reused: 0,
        from_cache: false,
        incremental: false,
    }
}

#[async_trait]
impl fm_application::corpus_themes::CorpusThemeCapability for ReadyThemes {
    async fn status(
        &self,
        scope: fm_semantic_worker::corpus_theme_storage::CorpusScope,
    ) -> Result<
        fm_semantic_worker::corpus_themes::CorpusThemeStatus,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    > {
        self.scopes.lock().unwrap().push(scope);
        Ok(fm_semantic_worker::corpus_themes::CorpusThemeStatus {
            index_revision: "revision-1".into(),
            document_count: 1,
            chunk_count: 4,
            model_id: "fixture-model".into(),
            profile_too_weak: false,
        })
    }

    async fn analyze(
        &self,
        scope: fm_semantic_worker::corpus_theme_storage::CorpusScope,
        _config: fm_semantic_worker::corpus_themes::CorpusThemeConfig,
        _cancellation: &CancellationToken,
    ) -> Result<
        fm_semantic_worker::corpus_themes::CorpusThemes,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    > {
        self.scopes.lock().unwrap().push(scope);
        Ok(ready_analysis())
    }

    async fn theme_sources(
        &self,
        _scope: fm_semantic_worker::corpus_theme_storage::CorpusScope,
        _theme: Option<u32>,
        _fingerprint: String,
        _limit: usize,
        _cancellation: &CancellationToken,
    ) -> Result<
        fm_semantic_worker::corpus_themes::ThemeSources,
        fm_application::corpus_themes::CorpusThemeCapabilityError,
    > {
        Ok(fm_semantic_worker::corpus_themes::ThemeSources {
            source_ids: Vec::new(),
            truncated: false,
        })
    }
}

#[tokio::test]
async fn corpus_theme_export_is_scoped_to_the_chosen_roots_and_written_through_the_provider() {
    let root_a = project_temp_dir("themes-export-a-");
    let root_b = project_temp_dir("themes-export-b-");
    std::fs::write(root_a.path().join("a.txt"), "Alpha document.").unwrap();
    std::fs::write(root_b.path().join("b.txt"), "Beta document.").unwrap();
    let out = project_temp_dir("themes-export-out-");
    let state = project_temp_dir("themes-export-state-");
    let library = library(&state);
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1910));
    let id_a = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root_a.path()).unwrap(),
    );
    let id_b = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root_b.path()).unwrap(),
    );
    let themes = Arc::new(ReadyThemes {
        scopes: Mutex::new(Vec::new()),
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(Arc::new(FakeSemanticCapability::new()))
    .with_corpus_theme_capability(themes.clone());
    for root in [id_a, id_b] {
        service
            .semantic_reconcile_enrolled_root(&HOST, root, CancellationToken::new())
            .await
            .unwrap();
    }

    let mut scope = entire_library_scope(workspace_id.into());
    scope.kind = fm_transport_dto::RagScopeKindDto::EnrolledRoots;
    scope.label = "Root A".into();
    scope.enrolled_root_ids = vec![id_a.to_string()];
    let request = |name: &str| fm_transport_dto::ExportCorpusThemesRequestDto {
        scope: scope.clone(),
        format: fm_transport_dto::CorpusThemeExportFormatDto::Markdown,
        destination: Location::from_native_path(&out.path().join(name))
            .unwrap()
            .into(),
        overwrite: false,
        themes: Vec::new(),
        labels: vec![fm_transport_dto::ThemeExportLabelDto {
            theme: 0,
            label: "Youth crime".into(),
        }],
        include_passages: false,
        include_documents: false,
        base_uri: None,
        facets: Vec::new(),
    };

    let response = service
        .export_corpus_themes(&HOST, request("themes.md"))
        .await
        .unwrap();
    assert_eq!(response.theme_count, 1);
    let written = std::fs::read_to_string(out.path().join("themes.md")).unwrap();
    assert_eq!(response.bytes_written, written.len() as u64);
    assert!(written.contains("# Corpus themes: Root A"));
    assert!(written.contains("## 1. Youth crime"));
    assert!(!written.contains("Secret document"), "passages are opt-in");
    {
        let scopes = themes.scopes.lock().unwrap();
        let analysed = scopes.last().expect("the worker was asked to analyse");
        assert_eq!(
            analysed.source_ids.len(),
            1,
            "only root A's file is analysed"
        );
    }

    // Opting in adds document text.
    let mut with_passages = request("with-passages.md");
    with_passages.include_passages = true;
    service
        .export_corpus_themes(&HOST, with_passages)
        .await
        .unwrap();
    assert!(
        std::fs::read_to_string(out.path().join("with-passages.md"))
            .unwrap()
            .contains("Secret document sentence.")
    );

    // An existing file is never replaced without overwrite.
    assert!(
        service
            .export_corpus_themes(&HOST, request("themes.md"))
            .await
            .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(out.path().join("themes.md")).unwrap(),
        written
    );

    // An unknown theme is rejected and nothing is written.
    let mut unknown = request("unknown.md");
    unknown.themes = vec![42];
    assert!(service.export_corpus_themes(&HOST, unknown).await.is_err());
    assert!(!out.path().join("unknown.md").exists());

    // A scope with no authorized root is refused before the worker is asked.
    let calls_before = themes.scopes.lock().unwrap().len();
    let mut empty = request("empty.md");
    empty.scope.enrolled_root_ids = Vec::new();
    assert!(service.export_corpus_themes(&HOST, empty).await.is_err());
    assert_eq!(themes.scopes.lock().unwrap().len(), calls_before);
}

/// The local filesystem where every file is a cloud placeholder whose contents were never
/// downloaded (iCloud Drive, OneDrive Files On-Demand). It counts reads, each of which would
/// download a real placeholder.
struct CloudPlaceholders {
    inner: fm_vfs_local::LocalFileSystemProvider,
    reads: AtomicUsize,
}

#[async_trait]
impl fm_vfs::FileSystemProvider for CloudPlaceholders {
    fn id(&self) -> fm_domain::ProviderId {
        self.inner.id()
    }
    fn schemes(&self) -> &'static [&'static str] {
        self.inner.schemes()
    }
    fn validate_location(&self, location: &Location) -> Result<(), fm_vfs::VfsError> {
        self.inner.validate_location(location)
    }
    fn capabilities(&self) -> fm_vfs::ProviderCapabilities {
        self.inner.capabilities()
    }
    async fn list(
        &self,
        location: &Location,
        options: fm_vfs::ListOptions,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        self.inner.list(location, options, cancellation).await
    }
    async fn metadata(
        &self,
        entry: &fm_vfs::EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        self.inner.metadata(entry, cancellation).await
    }
    async fn inspect(
        &self,
        entry: &fm_vfs::EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, fm_vfs::VfsError> {
        self.inner.inspect(entry, cancellation).await
    }
    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::EntryRef, fm_vfs::VfsError> {
        self.inner
            .create_directory(location, name, cancellation)
            .await
    }
    async fn rename(
        &self,
        source: &fm_vfs::EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::EntryRef, fm_vfs::VfsError> {
        self.inner.rename(source, destination, cancellation).await
    }
    async fn remove(
        &self,
        entry: &fm_vfs::EntryRef,
        options: fm_vfs::RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        self.inner.remove(entry, options, cancellation).await
    }
    async fn is_online_only(&self, location: &Location) -> bool {
        location.to_native_path().is_ok_and(|path| path.is_file())
    }
    async fn open_read(
        &self,
        entry: &fm_vfs::EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.open_read(entry, cancellation).await
    }
    async fn open_write(
        &self,
        destination: &Location,
        options: fm_vfs::WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        self.inner
            .open_write(destination, options, cancellation)
            .await
    }
    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        self.inner.watch(location, cancellation).await
    }
}

#[tokio::test]
async fn files_that_are_only_in_the_cloud_are_skipped_not_downloaded() {
    let root = project_temp_dir("cloud-only-root-");
    std::fs::write(
        root.path().join("notes.txt"),
        "semantic notes kept in iCloud",
    )
    .unwrap();
    std::fs::write(root.path().join("report.md"), "# Report kept in OneDrive").unwrap();
    let state = project_temp_dir("cloud-only-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x1950));
    let library = Arc::new(library(&state));
    let root_id = enrol(
        &library,
        workspace_id,
        Location::from_native_path(root.path()).unwrap(),
    );
    let placeholders = Arc::new(CloudPlaceholders {
        inner: fm_vfs_local::LocalFileSystemProvider::new(),
        reads: AtomicUsize::new(0),
    });
    let mut providers = fm_vfs::ProviderRegistry::new();
    providers.register(placeholders.clone());
    let indexing = fm_application::semantic_indexing::SemanticIndexingService::new(
        providers,
        fm_events::EventBus::default(),
    );
    indexing.set_semantic(fm_application::semantic::SemanticService::new(Arc::new(
        FakeSemanticCapability::new(),
    )));
    indexing.set_all_workspaces(vec![workspace_id]);

    let report = indexing
        .reconcile(library, &HOST, root_id, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(
        placeholders.reads.load(Ordering::SeqCst),
        0,
        "nothing was downloaded"
    );
    assert_eq!(report.observed_files, 0);
    assert_eq!(report.unreadable_files, 0, "a placeholder is not an error");
    let skipped = indexing.skipped_files(root_id);
    let cloud_only = skipped
        .iter()
        .find(|(reason, _)| *reason == EligibilityReason::OnlineOnly)
        .map(|(_, files)| files.len());
    assert_eq!(
        cloud_only,
        Some(2),
        "skipped as only in the cloud: {skipped:?}"
    );
}

fn enrol_single_file(
    library: &SemanticLibraryService,
    workspace_id: WorkspaceId,
    file: Location,
    mapping: fm_semantic_library::JsonlRecordMapping,
) -> RootId {
    let context = SemanticFolderContext::new(workspace_id, file.clone());
    let preview = library
        .preview_enrolment_with_options(&HOST, context.clone(), false, false, None, Some(mapping))
        .unwrap();
    let status = library
        .confirm_enrolment(
            &HOST,
            &preview.confirmation_id,
            preview.policy_revision,
            &context,
        )
        .unwrap();
    status
        .roots
        .iter()
        .find(|candidate| candidate.location == file)
        .expect("newly enrolled file root")
        .id
        .parse()
        .unwrap()
}

#[tokio::test]
async fn a_single_jsonl_file_is_enrolled_alone_and_its_key_mapping_reaches_the_worker() {
    let root = project_temp_dir("jsonl-file-root-");
    let feed = root.path().join("feed.jsonl");
    std::fs::write(
        &feed,
        "{\"headline\":\"Dam\",\"transcript\":\"floods\",\"link\":\"https://v.example/1\"}\n",
    )
    .unwrap();
    std::fs::write(root.path().join("sibling.jsonl"), "{\"text\":\"other\"}\n").unwrap();
    let state = project_temp_dir("jsonl-file-state-");
    let workspace_id = WorkspaceId::from(Uuid::from_u128(0x2832));
    let library = library(&state);
    let mapping = |reference: Option<&str>| fm_semantic_library::JsonlRecordMapping {
        title: Some("headline".to_owned()),
        body: vec!["transcript".to_owned()],
        reference: reference.map(str::to_owned),
        ..fm_semantic_library::JsonlRecordMapping::default()
    };
    let file = Location::from_native_path(&feed).unwrap();
    let root_id = enrol_single_file(&library, workspace_id, file.clone(), mapping(None));
    let capability = Arc::new(MediaRecordingCapability {
        inner: FakeSemanticCapability::new(),
        ingested: Mutex::new(Vec::new()),
        metadata: Mutex::new(Vec::new()),
    });
    let service = FileManagerService::new(
        RuntimeKindDto::Tauri,
        state.path().join("workspaces"),
        state.path().join("settings"),
    )
    .with_semantic_library_service(library)
    .with_semantic_capability(capability.clone());

    let first = service
        .semantic_reconcile_enrolled_root(&HOST, root_id, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(first.observed_files, 1, "the sibling file is not indexed");
    {
        let metadata = capability.metadata.lock().unwrap();
        assert_eq!(metadata.len(), 1);
        let sent = metadata[0]
            .get("jsonl_mapping")
            .expect("mapping reaches the worker");
        let parsed: fm_semantic_library::JsonlRecordMapping = serde_json::from_str(sent).unwrap();
        assert_eq!(parsed, mapping(None));
    }

    assert_eq!(
        service.semantic_library_status(&HOST).await.unwrap().roots[0].indexed_occurrences,
        1
    );
}
