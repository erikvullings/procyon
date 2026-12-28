//! The `FileManagerService` capabilities for git actions on files (task 0526).

use super::*;
use crate::files::git_files;

impl FileManagerService {
    /// The two sides to compare: the committed version with the current one, or a commit with its
    /// parent.
    ///
    /// # Errors
    /// Not a file of a working tree, or no committed version.
    pub async fn git_file_diff(
        &self,
        request: fm_transport_dto::GitFileDiffRequestDto,
    ) -> Result<fm_transport_dto::GitFileDiffResponseDto, ApplicationError> {
        git_files::file_diff(request).await
    }

    /// Stages or unstages entries of one working tree.
    ///
    /// # Errors
    /// Entries outside a working tree, or `git` refusing.
    pub async fn git_stage(
        &self,
        request: fm_transport_dto::GitStageRequestDto,
    ) -> Result<(), ApplicationError> {
        let locations = request.locations.into_iter().map(Into::into).collect();
        git_files::set_staged(locations, request.staged).await
    }

    /// Restores a file from `HEAD`, keeping what it held in the trash.
    ///
    /// # Errors
    /// Nothing to discard, no usable trash, or `git` refusing.
    pub async fn git_discard(
        &self,
        request: fm_transport_dto::GitDiscardRequestDto,
    ) -> Result<(), ApplicationError> {
        git_files::discard(Arc::clone(&self.platform), request.location.into()).await
    }

    /// What the next commit of a working tree would contain.
    ///
    /// # Errors
    /// Outside a working tree.
    pub async fn git_staged(
        &self,
        request: fm_transport_dto::GitStagedRequestDto,
    ) -> Result<fm_transport_dto::GitStagedResponseDto, ApplicationError> {
        git_files::staged(request.location.into()).await
    }

    /// Every directory the repository owning a location uses, for hosts that limit folders.
    #[must_use]
    pub fn git_repository_dirs(
        &self,
        location: &fm_transport_dto::LocationDto,
    ) -> Option<Vec<std::path::PathBuf>> {
        git_files::repository_dirs(&location.clone().into())
    }
}
