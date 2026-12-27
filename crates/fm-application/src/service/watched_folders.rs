//! The `FileManagerService` capabilities for watched folders.

use super::*;

impl FileManagerService {
    /// Proposes initial cleanup moves without changing the folder or starting a watch.
    pub async fn preview_watched_folder_cleanup(
        &self,
        root: &Location,
        model: &dyn sendril_agent::SideModel,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<crate::CleanupPreview, ApplicationError> {
        crate::files::watched_folders::preview_cleanup(
            &self.model_files,
            root,
            model.input_bytes(),
            cancellation,
            |prompt| async move {
                model
                    .complete(crate::files::watched_folders::CLEANUP_INSTRUCTIONS, &prompt)
                    .await
                    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
            },
        )
        .await
    }

    /// Starts a read-only cleanup preview through the configured chat role.
    pub fn start_watched_folder_cleanup(&self, root: Location) -> Result<Uuid, ApplicationError> {
        self.cleanup_jobs
            .start(self.model_files.clone(), self.llm_profiles.clone(), root)
    }

    /// Collects a finished cleanup preview once, or returns no preview while the job is running.
    pub fn take_watched_folder_cleanup(
        &self,
        id: Uuid,
    ) -> Result<Option<crate::CleanupPreview>, ApplicationError> {
        self.cleanup_jobs.take(id)
    }

    /// Cancels and discards a cleanup preview.
    pub fn cancel_watched_folder_cleanup(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.cleanup_jobs.cancel(id)
    }

    /// Resumes watched-folder work on the host's Tokio runtime.
    pub fn start_watched_folder_worker(&self) {
        if tokio::runtime::Handle::try_current().is_ok() {
            self.folder_filing.start();
        }
    }

    /// Installs the host's filesystem access policy for background filing.
    pub fn set_watched_folder_access(
        &self,
        access: impl Fn(&fm_transport_dto::LocationDto) -> bool + Send + Sync + 'static,
    ) {
        self.folder_filing.set_access(access);
    }

    /// Manages watched folders and their read-only preview jobs.
    pub async fn watched_folder(
        &self,
        request: fm_transport_dto::watched_folders::OrganizerRequest,
    ) -> Result<fm_transport_dto::watched_folders::OrganizerResponse, ApplicationError> {
        self.folder_filing
            .manage(request, &self.cleanup_jobs, &self.llm_profiles)
            .await
    }
}
