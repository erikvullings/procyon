//! The `FileManagerService` capabilities for search.

use super::*;
use crate::rejection::{Rejection, reason};

impl FileManagerService {
    /// Starts a cancellable recursive filename search over one or more
    /// roots, streaming matches to `request.workspace_id` over the event
    /// bus as they are found (spec §24, task 0068).
    pub async fn start_search(
        &self,
        mut request: StartSearchRequestDto,
    ) -> Result<StartSearchResponseDto, ApplicationError> {
        self.seed_similar_search(&mut request).await?;
        let semantic_library = self.semantic_library().await;
        let vocabulary_store = self
            .vocabularies
            .open()
            .map_err(crate::semantic_vocabulary::vocabulary_error)?;
        self.search_comparison
            .start_search(request, Some(&semantic_library), Some(&vocabulary_store))
            .await
    }

    /// Cancels a running search, stopping its traversal promptly.
    pub fn cancel_search(&self, search_id: Uuid) -> Result<(), ApplicationError> {
        self.search_comparison.cancel_search(search_id)
    }

    /// Starts a new cancellable directory comparison, streaming compared
    /// entries to `request.workspace_id` over the event bus as they are
    /// found (spec §16 milestone 5, task 0075).
    pub fn start_comparison(
        &self,
        mut request: StartComparisonRequestDto,
    ) -> Result<StartComparisonResponseDto, ApplicationError> {
        // What the request leaves open comes from the settings (task 0514).
        {
            let settings = self
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if request.case_insensitive.is_none() {
                request.case_insensitive = match settings.compare_case {
                    fm_settings::CompareCase::Auto => None,
                    fm_settings::CompareCase::Ignore => Some(true),
                    fm_settings::CompareCase::Match => Some(false),
                };
            }
            if request.timestamp_tolerance_seconds.is_none() {
                request.timestamp_tolerance_seconds =
                    Some(settings.compare_timestamp_tolerance_seconds);
            }
            request.ignore_hour_shift |= settings.compare_ignore_hour_shift;
        }
        self.search_comparison.start_comparison(request)
    }

    /// Cancels a running comparison, stopping its traversal promptly.
    pub fn cancel_comparison(&self, comparison_id: Uuid) -> Result<(), ApplicationError> {
        self.search_comparison.cancel_comparison(comparison_id)
    }

    /// Returns a bounded page of a comparison's results, optionally
    /// restricted to non-identical entries (spec §16 milestone 5: "can be
    /// filtered to differences only").
    pub fn get_comparison_page(
        &self,
        comparison_id: Uuid,
        offset: u64,
        limit: u16,
        differences_only: bool,
    ) -> Result<ComparisonPageDto, ApplicationError> {
        self.search_comparison
            .comparison_page(comparison_id, offset, limit, differences_only)
    }

    /// Proposes a sync plan from a comparison's current results. Never
    /// touches a filesystem (spec §35): it only reads the comparison's
    /// already-computed results.
    pub fn generate_sync_plan(
        &self,
        comparison_id: Uuid,
        request: GenerateSyncPlanRequestDto,
    ) -> Result<SyncPlanDto, ApplicationError> {
        self.search_comparison
            .generate_sync_plan(comparison_id, request)
    }

    /// Applies a (possibly user-edited) sync plan: every non-`skip` row
    /// starts one ordinary `copy` or `trash` operation through the existing
    /// operation engine, with the normal conflict, progress and
    /// cancellation semantics (spec §35: nothing runs without this explicit,
    /// reviewed call).
    pub fn apply_sync_plan(
        &self,
        comparison_id: Uuid,
        request: ApplySyncPlanRequestDto,
    ) -> Result<ApplySyncPlanResponseDto, ApplicationError> {
        self.search_comparison
            .apply_sync_plan(comparison_id, request, &self.operations)
    }

    /// Starts a cancellable checksum job over a selection, streaming results
    /// to `request.workspace_id` over the event bus (spec §18
    /// `core.calculateChecksum`, task 0077).
    ///
    /// Rejected up front when any entry's provider does not advertise
    /// [`fm_vfs::ProviderCapabilities::CHECKSUM`] (spec §6).
    pub fn start_checksums(
        &self,
        request: StartChecksumRequestDto,
    ) -> Result<StartChecksumResponseDto, ApplicationError> {
        self.checksums.start_checksums(request)
    }

    /// Cancels a running checksum job.
    pub fn cancel_checksums(&self, job_id: Uuid) -> Result<(), ApplicationError> {
        self.checksums.cancel_checksums(job_id)
    }

    /// Returns a bounded page of a checksum job's results.
    pub fn get_checksum_page(
        &self,
        job_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<ChecksumPageDto, ApplicationError> {
        self.checksums.get_checksum_page(job_id, offset, limit)
    }

    /// Renders a job's results as coreutils-compatible checksum-file text.
    ///
    /// Returns the text rather than writing a file: saving goes through the
    /// caller's normal write path, so this never becomes a second,
    /// unaudited way to create a file (spec §35).
    pub fn render_checksum_file(
        &self,
        job_id: Uuid,
        request: RenderChecksumFileRequestDto,
    ) -> Result<ChecksumFileDto, ApplicationError> {
        self.checksums.render_checksum_file(job_id, request)
    }

    /// Writes a job's results to a checksum file through the provider's
    /// normal `WRITE` path (task 0077).
    ///
    /// Deliberately server-side rather than a host-native save dialog: this
    /// keeps every file this application creates on one audited,
    /// capability-gated path (spec §35), and makes saving behave identically
    /// under the Axum and Tauri hosts.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::NotFound`] for an unknown job, and an
    /// invalid-request error if the destination's provider cannot be
    /// resolved, lacks `WRITE`, or already holds a file and `overwrite` is
    /// false.
    pub async fn save_checksum_file(
        &self,
        job_id: Uuid,
        request: fm_transport_dto::SaveChecksumFileRequestDto,
    ) -> Result<fm_transport_dto::SaveChecksumFileResponseDto, ApplicationError> {
        self.checksums
            .save_checksum_file(job_id, request, &self.providers)
            .await
    }

    /// Verifies a job's computed digests against an existing checksum file,
    /// reporting per-entry match, mismatch or missing.
    pub fn verify_checksum_file(
        &self,
        job_id: Uuid,
        request: VerifyChecksumFileRequestDto,
    ) -> Result<VerificationReportDto, ApplicationError> {
        self.checksums.verify_checksum_file(job_id, request)
    }

    /// Starts a cancellable duplicate scan across one or more roots, using
    /// the staged size -> partial-hash -> full-hash strategy (task 0077).
    pub fn start_duplicate_scan(
        &self,
        request: StartDuplicateScanRequestDto,
    ) -> Result<StartDuplicateScanResponseDto, ApplicationError> {
        self.checksums.start_duplicate_scan(request)
    }

    /// Cancels a running duplicate scan.
    pub fn cancel_duplicate_scan(&self, scan_id: Uuid) -> Result<(), ApplicationError> {
        self.checksums.cancel_duplicate_scan(scan_id)
    }

    /// Returns a bounded page of a duplicate scan's grouped results.
    pub fn get_duplicate_page(
        &self,
        scan_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<DuplicatePageDto, ApplicationError> {
        self.checksums.get_duplicate_page(scan_id, offset, limit)
    }

    /// Replaces the query of a "find similar" search by the seed file's own text.
    async fn seed_similar_search(
        &self,
        request: &mut StartSearchRequestDto,
    ) -> Result<(), ApplicationError> {
        let Some(semantic) = request
            .structured_query
            .as_mut()
            .filter(|query| query.mode == fm_transport_dto::SearchModeDto::Semantic)
            .and_then(|query| query.semantic.as_mut())
        else {
            return Ok(());
        };
        let Some(seed) = semantic.similar_to.clone() else {
            return Ok(());
        };
        let seed = fm_domain::Location::from(seed);
        let outcome = self
            .convert_document_for_semantics(seed, tokio_util::sync::CancellationToken::new())
            .await?;
        semantic.query =
            crate::files::similar_files::similarity_query(&outcome).ok_or_else(|| {
                ApplicationError::from(Rejection::new(
                    reason::SIMILAR_NO_TEXT,
                    "the file holds no text to compare with",
                ))
            })?;
        Ok(())
    }
}
