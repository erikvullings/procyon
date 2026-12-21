//! The `FileManagerService` capabilities for undoing what an agent changed (task 0397).

use super::*;

impl FileManagerService {
    /// The turns of a conversation (its id) or terminal session that changed files, oldest first.
    pub fn list_agent_checkpoints(&self, key: &str) -> Vec<fm_transport_dto::AgentCheckpointDto> {
        self.agent_ledger
            .changed_turns(key)
            .into_iter()
            .map(|checkpoint| fm_transport_dto::AgentCheckpointDto {
                turn: u32::try_from(checkpoint.turn).unwrap_or(u32::MAX),
                question: checkpoint.question,
                files: checkpoint.files.into_iter().map(|file| file.path).collect(),
            })
            .collect()
    }

    /// Puts the files an agent changed back as they were before `turn`. A file edited since is
    /// reported and nothing is written, unless the request forces it.
    pub async fn rewind_agent_files(
        &self,
        request: fm_transport_dto::RewindAgentFilesRequestDto,
    ) -> Result<fm_transport_dto::AgentRewindReportDto, ApplicationError> {
        let problem = |items: Vec<sendril_agent::checkpoint::RewindConflict>| {
            items
                .into_iter()
                .map(|item| fm_transport_dto::AgentRewindProblemDto {
                    path: item.path,
                    reason: item.reason,
                })
                .collect()
        };
        let report = crate::agent::agent_host::rewind_changes(
            &self.agent_ledger,
            &self.providers,
            &request.folder,
            &request.key,
            request.turn as usize,
            request.force,
        )
        .await
        .ok_or(ApplicationError::ProviderUnavailable)?;
        let complete = report.is_complete();
        Ok(fm_transport_dto::AgentRewindReportDto {
            restored: report.restored,
            removed: report.removed,
            conflicts: problem(report.conflicts),
            failed: problem(report.failed),
            complete,
        })
    }
}
