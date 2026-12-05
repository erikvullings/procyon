//! The `FileManagerService` capabilities for semantic indexing.

use super::*;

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
}
