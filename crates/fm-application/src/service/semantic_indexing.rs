//! The `FileManagerService` capabilities for semantic indexing.

use super::*;
use crate::semantic_host::semantic_indexing_policy::persist_reindex_pending;

/// How long the worker holding the previous model gets to stop before a model-change reindex.
const MODEL_CHANGE_WORKER_SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

impl FileManagerService {
    /// Accepts the recorded indexing failures of one folder so they stop being listed.
    pub fn semantic_dismiss_failed_sources(&self, root_id: fm_semantic_library::RootId) {
        self.semantic_indexing.dismiss_failed_sources(root_id);
    }

    /// Reconciles one explicitly enrolled root into the active semantic worker.
    ///
    /// This is opt-in application orchestration for a trusted host command. It
    /// is never triggered by ordinary HTTP or library-enrolment methods.
    pub async fn semantic_reconcile_enrolled_root(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<SemanticIndexingReport, SemanticIndexingError> {
        self.refresh_semantic_workspace_directory().await;
        self.semantic_indexing
            .reconcile(self.semantic_library().await, access, root_id, cancellation)
            .await
    }

    /// Warms the semantic worker in the background and keeps it resident while
    /// semantic search is enabled and was used recently, until `shutdown`.
    ///
    /// Trusted desktop hosts spawn this once at startup; it never blocks the
    /// caller's startup path and only logs worker failures.
    pub async fn keep_semantic_worker_resident(
        &self,
        shutdown: tokio_util::sync::CancellationToken,
    ) {
        crate::semantic_residency::keep_resident(
            &self.semantic,
            crate::semantic_residency::SemanticResidencyPolicy::default(),
            || async {
                self.semantic_library_status(&SemanticAccessContext::Host)
                    .await
                    .is_ok_and(|status| status.available && !status.roots.is_empty())
            },
            shutdown,
        )
        .await;
    }

    /// Reconciles every available enrolled root into the active semantic worker.
    ///
    /// Trusted hosts invoke this at startup so interrupted or previously failed
    /// enrolment work is repaired without requiring the user to enrol again.
    pub async fn semantic_reconcile_all_enrolled_roots(
        &self,
        access: &SemanticAccessContext,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> crate::semantic_model_change::SemanticModelChangeReindexReport {
        self.refresh_semantic_workspace_directory().await;
        crate::semantic_model_change::reconcile_enrolled_roots(
            &self.semantic_indexing,
            self.semantic_library().await,
            access,
            cancellation,
            None,
        )
        .await
    }

    /// Rebuilds every enrolled root's index after the active model changed.
    ///
    /// This is opt-in application orchestration for a trusted host command,
    /// invoked once model activation is already durable. It is never triggered
    /// by ordinary HTTP or library-enrolment methods. A failed pass is
    /// reported, never rolled back into consent or model state.
    pub async fn semantic_reindex_after_model_change(
        &self,
        access: &SemanticAccessContext,
        grace: Duration,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> crate::semantic_model_change::SemanticModelChangeReindexReport {
        self.refresh_semantic_workspace_directory().await;
        crate::semantic_model_change::reindex_after_model_change(
            &self.semantic,
            &self.semantic_indexing,
            self.semantic_library().await,
            access,
            grace,
            cancellation,
        )
        .await
    }

    /// Chooses whether this service indexes enrolled folders on its own (task 0417).
    ///
    /// The default is [`SemanticIndexingPolicy::Unmanaged`](crate::SemanticIndexingPolicy): consent
    /// is recorded and nothing indexes until a trusted caller asks. A host that owns its worker and
    /// models builds the service with a managed policy, and every host adapter then gets the same
    /// follow-up work from the same service methods.
    #[must_use]
    pub fn with_semantic_indexing_policy(mut self, policy: crate::SemanticIndexingPolicy) -> Self {
        self.semantic_indexing_policy = policy;
        self
    }

    /// The indexing policy this service was built with.
    #[must_use]
    pub const fn semantic_indexing_policy(&self) -> &crate::SemanticIndexingPolicy {
        &self.semantic_indexing_policy
    }

    /// Reconciles one root in the background when the policy is managed.
    ///
    /// Failures are logged, never returned: the consent change that triggered this is already
    /// durable and must not be undone by an indexing failure.
    pub(crate) async fn start_managed_root_reconcile(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        trigger: &'static str,
    ) {
        if !self.semantic_indexing_policy.is_managed() {
            return;
        }
        self.refresh_semantic_workspace_directory().await;
        let indexing = Arc::clone(&self.semantic_indexing);
        let library = self.semantic_library().await;
        let access = access.clone();
        tokio::spawn(async move {
            if let Err(error) = indexing
                .reconcile(
                    library,
                    &access,
                    root_id,
                    tokio_util::sync::CancellationToken::new(),
                )
                .await
            {
                tracing::error!(
                    root_id = %root_id,
                    error = %error,
                    trigger,
                    "semantic indexing of an enrolled folder failed"
                );
            }
        });
    }

    /// After a component install, rebuilds every enrolled root's index when it activated a
    /// different model and the policy is managed. Returns once the rebuild has finished.
    pub(crate) async fn reindex_after_install_if_model_changed(
        &self,
        previous: Option<&crate::semantic_components::SemanticModelSelection>,
        active: Option<&crate::semantic_components::SemanticModelSelection>,
    ) -> Result<(), SemanticComponentError> {
        if !self.semantic_indexing_policy.is_managed()
            || !crate::semantic_host::semantic_indexing_policy::model_changed_after_install(
                previous, active,
            )
        {
            return Ok(());
        }
        self.mark_reindex_pending()?;
        self.reindex_enrolled_roots_for_the_new_model().await;
        Ok(())
    }

    /// Records that a model reindex is pending, so a restart resumes it. The marker is written
    /// before activation so a crash in between resumes the rebuild.
    pub(crate) fn mark_reindex_pending(&self) -> Result<(), SemanticComponentError> {
        match self.semantic_indexing_policy.reindex_pending_marker() {
            Some(marker) => persist_reindex_pending(marker),
            None => Ok(()),
        }
    }

    /// Feeds every enrolled root to the model that was just activated.
    ///
    /// The newly activated model owns its own empty index, so without this the library would
    /// report enrolled roots that no longer answer any query. Activation is already durable here:
    /// failures are logged rather than undone.
    pub(crate) async fn reindex_enrolled_roots_for_the_new_model(&self) {
        let report = self
            .semantic_reindex_after_model_change(
                &SemanticAccessContext::Host,
                MODEL_CHANGE_WORKER_SHUTDOWN_GRACE,
                tokio_util::sync::CancellationToken::new(),
            )
            .await;
        if let Some(failure) = &report.restart_failure {
            tracing::error!(
                error = %failure,
                "semantic worker holding the previous model could not be stopped"
            );
        }
        for root in &report.unavailable_roots {
            tracing::warn!(
                root_id = %root,
                "semantic reindex skipped an unreachable enrolled root after the model change"
            );
        }
        for failure in &report.failures {
            tracing::error!(
                root_id = %failure.root_id,
                error = %failure.reason,
                "semantic reindex failed after the model change"
            );
        }
        if report.failed_occurrences > 0 {
            tracing::error!(
                failed_occurrences = report.failed_occurrences,
                "semantic model reindex left documents unsearchable"
            );
        }
        if !report.is_complete() {
            return;
        }
        if let Some(marker) = self.semantic_indexing_policy.reindex_pending_marker()
            && let Err(error) = std::fs::remove_file(marker)
        {
            tracing::error!(
                path = %marker.display(),
                error = %error,
                "semantic model reindex completed but its pending marker could not be cleared"
            );
            return;
        }
        tracing::info!(
            roots = report.reindexed_roots.len(),
            occurrences = report.ingested_occurrences,
            failed_occurrences = report.failed_occurrences,
            "semantic reindex rebuilt enrolled roots for the newly active model"
        );
    }

    /// Brings indexing up to date after a start: restores the remembered model, then either
    /// resumes an interrupted model-change reindex or reconciles every enrolled root.
    ///
    /// Does nothing unless the policy is managed. Reconciliation must follow the restore: until the
    /// remembered model is active the service resolves the default library, which has no enrolled
    /// roots, so an earlier pass would index nothing and leave the restored library's index empty.
    pub async fn resume_semantic_indexing_on_startup(&self) {
        if !self.semantic_indexing_policy.is_managed() {
            return;
        }
        match self.restore_remembered_semantic_model().await {
            Ok(true) => tracing::info!("restored the remembered semantic model"),
            Ok(false) => {}
            Err(error) => tracing::warn!(%error, "restoring the remembered semantic model failed"),
        }
        let interrupted = self
            .semantic_indexing_policy
            .reindex_pending_marker()
            .is_some_and(std::path::Path::is_file);
        if interrupted {
            tracing::info!(
                "semantic startup: reindexing every enrolled root because a model change was \
interrupted (reindex-pending marker present)"
            );
            self.reindex_enrolled_roots_for_the_new_model().await;
        } else {
            tracing::info!(
                "semantic startup: scanning every enrolled root (the regular pass on launch; \
vectors of unchanged chunks are reused)"
            );
            self.reconcile_all_enrolled_roots_logged().await;
        }
    }

    async fn reconcile_all_enrolled_roots_logged(&self) {
        let report = self
            .semantic_reconcile_all_enrolled_roots(
                &SemanticAccessContext::Host,
                tokio_util::sync::CancellationToken::new(),
            )
            .await;
        for root in &report.unavailable_roots {
            tracing::warn!(
                root_id = %root,
                "semantic startup reconciliation skipped an unreachable enrolled root"
            );
        }
        for failure in &report.failures {
            tracing::error!(
                root_id = %failure.root_id,
                error = %failure.reason,
                "semantic startup reconciliation failed"
            );
        }
        if report.failed_occurrences > 0 {
            tracing::error!(
                failed_occurrences = report.failed_occurrences,
                "semantic startup reconciliation left documents unsearchable"
            );
        }
        if report.is_complete() {
            tracing::info!(
                roots = report.reindexed_roots.len(),
                occurrences = report.ingested_occurrences,
                failed_occurrences = report.failed_occurrences,
                unreadable_files = report.unreadable_files,
                unreadable_directories = report.unreadable_directories,
                "semantic startup reconciliation completed"
            );
        }
    }
}
