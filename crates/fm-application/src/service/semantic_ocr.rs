//! The `FileManagerService` capabilities for semantic ocr.

use super::*;

impl FileManagerService {
    /// Replaces the inert host default with an explicitly configured desktop
    /// OCR remediation capability.
    #[must_use]
    pub fn with_semantic_ocr_service(mut self, service: SemanticOcrService) -> Self {
        self.semantic_ocr = self.semantic_ocr.with_jobs(service);
        self
    }

    /// Returns the backend-authoritative OCR availability, consent, reported
    /// files, and durable job history.
    #[must_use]
    pub fn semantic_ocr_status(&self) -> SemanticOcrStatus {
        self.semantic_ocr.status()
    }

    /// Verifies once, at startup, that enabled OCR still has a usable OCRmyPDF.
    ///
    /// When it has vanished, OCR consent is withdrawn and a warning notification (code
    /// `semanticOcrUnavailable`) is published so the GUI can tell the user. Settings pages never
    /// probe the executable themselves; this is the only recurring check.
    pub async fn verify_semantic_ocr_on_startup(&self) {
        if self.semantic_ocr.verify_on_startup().await.is_some() {
            self.events.publish(
                EventAudience::Global,
                BackendEventPayload::NotificationCreated {
                    notification: NotificationPayload::new(
                        NotificationLevelPayload::Warning,
                        "OCR was turned off because OCRmyPDF is no longer available.",
                    )
                    .with_code(fm_events::notification_codes::SEMANTIC_OCR_UNAVAILABLE),
                },
            );
        }
    }

    /// Persists explicit OCR consent and retires any worker whose process
    /// configuration was built from the previous value.
    ///
    /// # Errors
    ///
    /// Returns an availability, persistence, or worker-restart failure.
    pub async fn set_semantic_ocr_consent(
        &self,
        enabled: bool,
    ) -> Result<SemanticOcrStatus, SemanticOcrError> {
        self.semantic_ocr.set_consent(&self.semantic, enabled).await
    }

    /// Persists the opt-in to replace original local PDFs with their OCR'd
    /// version (task 0286) and retires the worker so its output-retention
    /// configuration matches. Requires OCR consent when enabling.
    ///
    /// # Errors
    ///
    /// Returns a consent, persistence, or worker-restart failure.
    pub async fn set_semantic_ocr_replace_original(
        &self,
        enabled: bool,
    ) -> Result<SemanticOcrStatus, SemanticOcrError> {
        self.semantic_ocr
            .set_replace_original(&self.semantic, enabled)
            .await
    }

    /// Expands one of the four user-visible scopes against the current
    /// backend-owned OCR report and enqueues only exact reported targets.
    ///
    /// # Errors
    ///
    /// Returns a typed consent, availability, stale-target, bound, or
    /// persistence failure.
    pub fn start_semantic_ocr_remediation(
        &self,
        scope: OcrRemediationScope,
    ) -> Result<OcrRemediationJob, SemanticOcrError> {
        self.semantic_ocr.start(scope)
    }

    /// Cancels one queued or running OCR remediation job.
    ///
    /// # Errors
    ///
    /// Returns a not-found or persistence failure.
    pub fn cancel_semantic_ocr_remediation(
        &self,
        id: &OcrRemediationJobId,
    ) -> Result<OcrRemediationJob, SemanticOcrError> {
        self.semantic_ocr.cancel(id)
    }

    /// Requeues any durable OCR jobs interrupted by the previous process.
    ///
    /// # Errors
    ///
    /// Returns a persistence failure.
    pub fn recover_semantic_ocr_remediation_jobs(&self) -> Result<(), SemanticOcrError> {
        self.semantic_ocr.recover()
    }

    /// Makes allowed OCRmyPDF queue every reported scanned PDF by itself (trusted desktop hosts).
    pub fn enable_automatic_semantic_ocr(&self) {
        self.semantic_ocr.enable_automatic();
    }

    /// Allowing OCRmyPDF means scanned PDFs are queued as they are reported.
    pub(super) fn spawn_automatic_ocr_scan(
        self: &Arc<Self>,
        shutdown: &tokio_util::sync::CancellationToken,
    ) {
        let scanner = Arc::clone(self);
        let scanner_shutdown = shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = scanner_shutdown.cancelled() => break,
                    () = tokio::time::sleep(AUTOMATIC_OCR_INTERVAL) => {}
                }
                if let Err(error) = scanner.semantic_ocr.auto_enqueue() {
                    tracing::debug!(%error, "automatic OCR has nothing to queue");
                }
            }
        });
    }

    /// Runs the single-consumer OCR remediation queue until host shutdown.
    pub async fn run_semantic_ocr_remediation_jobs(
        self: Arc<Self>,
        shutdown: tokio_util::sync::CancellationToken,
    ) {
        self.spawn_automatic_ocr_scan(&shutdown);
        loop {
            let claimed = tokio::select! {
                () = shutdown.cancelled() => break,
                claimed = self.semantic_ocr.claim_next() => {
                    match claimed {
                        Ok(claimed) => claimed,
                        Err(error) => {
                            tracing::error!(%error, "OCR remediation queue could not persist a claimed job");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                    }
                },
            };
            if let Err(error) = self
                .semantic_ocr
                .process(self.semantic_library().await, claimed)
                .await
            {
                tracing::error!(%error, "OCR remediation job state could not be persisted");
            }
        }
    }
}
