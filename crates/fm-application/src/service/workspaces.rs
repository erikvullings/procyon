//! The `FileManagerService` capabilities for workspaces.

use super::*;

impl FileManagerService {
    /// Runs the workspace startup lifecycle (spec §5.3.7): selects an
    /// explicitly requested workspace, otherwise the last-active one,
    /// otherwise creates a default.
    pub async fn start_workspace(
        &self,
        requested_workspace_id: Option<Uuid>,
    ) -> Result<WorkspaceDto, ApplicationError> {
        self.folder_filing.start();
        let workspace = self
            .workspaces
            .start(requested_workspace_id.map(Into::into))
            .await?;
        Ok(workspace.into())
    }

    /// Lists every stored workspace as a lightweight summary (spec §5.3.12
    /// `listWorkspaces`).
    pub async fn list_workspaces(&self) -> Result<Vec<WorkspaceSummaryDto>, ApplicationError> {
        let summaries = self.workspaces.list().await?;
        Ok(summaries.into_iter().map(Into::into).collect())
    }

    /// Loads a single workspace by id (spec §5.3.12 `getWorkspace`).
    pub async fn get_workspace(&self, id: Uuid) -> Result<WorkspaceDto, ApplicationError> {
        let workspace = self.workspaces.load(id.into()).await?;
        Ok(workspace.into())
    }

    /// Creates and persists a new workspace (spec §5.3.12 `createWorkspace`).
    pub async fn create_workspace(
        &self,
        name: Option<String>,
    ) -> Result<WorkspaceDto, ApplicationError> {
        let workspace = self.workspaces.create(name).await?;
        Ok(workspace.into())
    }

    /// Deletes a workspace (spec §5.3.12 `deleteWorkspace`).
    ///
    /// Semantic detachment runs *before* the repository delete and must
    /// succeed. The ordering is deliberate: detaching only removes a
    /// workspace's authorization references from globally enrolled roots, so if
    /// the repository delete then fails the workspace survives with a strictly
    /// narrower semantic scope — never with dangling scopes naming a workspace
    /// that no longer exists. Narrowing can only deny access, and re-enrolling
    /// the folder from the surviving workspace restores it; the reverse
    /// ordering would leave revoked-workspace scopes behind whenever
    /// detachment failed. Detachment is idempotent, so a retried delete is
    /// safe. When no semantic capability is configured, or the library is a
    /// read-only administrator-provisioned server library, detachment is a
    /// no-op and workspace deletion is unaffected.
    /// Deletes a workspace and then drops the semantic references that named
    /// it (spec §5.3.12 `deleteWorkspace`).
    ///
    /// The order is deliberate. The workspace repository is authoritative, and
    /// it and the semantic library are two independent stores that cannot
    /// commit atomically; sequencing the semantic mutation first would revoke
    /// the references of a workspace that a stale revision, a missing
    /// workspace, or a repository I/O failure then left alive. Deleting first
    /// means a semantic failure can only leave *extra* references behind, and
    /// those are unreachable because every semantic call validates that the
    /// workspace still exists. The detachment is idempotent and stays queued,
    /// so the next semantic operation completes it.
    pub async fn delete_workspace(
        &self,
        id: Uuid,
        expected_revision: Option<u64>,
    ) -> Result<(), ApplicationError> {
        self.workspaces.delete(id.into(), expected_revision).await?;
        self.directories
            .set_tree_watches(id.into(), Vec::new())
            .await;
        let _ = self.semantic_library().await.detach_workspace(id.into());
        Ok(())
    }

    /// Selects an existing workspace as the last-active workspace (spec
    /// §5.3.12 `openWorkspace`).
    pub async fn open_workspace(&self, id: Uuid) -> Result<WorkspaceDto, ApplicationError> {
        let workspace = self.workspaces.open(id.into()).await?;
        Ok(workspace.into())
    }

    /// Forks a new ephemeral (per-window) workspace from `source_id`'s current shape,
    /// or the hardcoded default shape if `None` (ephemeral per-window workspaces spec
    /// follow-up).
    pub async fn fork_workspace(
        &self,
        source_id: Option<Uuid>,
    ) -> Result<WorkspaceDto, ApplicationError> {
        let workspace = self.workspaces.fork(source_id.map(Into::into)).await?;
        Ok(workspace.into())
    }

    /// Writes an ephemeral workspace's current shape back into `target_id`, or - if omitted -
    /// the named workspace it was forked from, creating one if it was seeded from the hardcoded
    /// default (ephemeral per-window workspaces spec follow-up). Returns the target named
    /// workspace, not the ephemeral one.
    pub async fn resync_workspace(
        &self,
        ephemeral_id: Uuid,
        target_id: Option<Uuid>,
    ) -> Result<WorkspaceDto, ApplicationError> {
        let workspace = self
            .workspaces
            .resync(ephemeral_id.into(), target_id.map(Into::into))
            .await?;
        Ok(workspace.into())
    }

    /// Applies a semantic workspace mutation command (spec §5.3.9, §5.3.12
    /// `applyWorkspaceCommand`).
    pub async fn apply_workspace_command(
        &self,
        command: WorkspaceCommandDto,
    ) -> Result<WorkspaceDto, ApplicationError> {
        let memory = crate::workspace::ViewMemory {
            settings: &self.settings,
            store: &self.settings_store,
        };
        let workspace = self
            .workspaces
            .apply_command_remembering_views(command.into(), &memory)
            .await?;
        Ok(workspace.into())
    }

    /// Forgets the remembered view of a folder; returns whether one existed (task 0270).
    pub fn forget_folder_view(
        &self,
        location: fm_transport_dto::LocationDto,
    ) -> Result<bool, ApplicationError> {
        let location = Location::from(location);
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !settings.forget_folder_view(&location) {
            return Ok(false);
        }
        self.settings_store
            .save(&settings)
            .map_err(|_| ApplicationError::Internal)?;
        Ok(true)
    }
}
