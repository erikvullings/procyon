//! Remembered folder views around workspace commands (task 0270).
//!
//! A command that changes a tab's view records it for the tab's folder; a navigation to a folder
//! with a remembered view re-applies it. The memory sits behind the workspace service, so both
//! hosts and every client behave identically and no client-side storage is involved.

use std::sync::{Mutex, PoisonError};

use fm_domain::{PaneId, TabId, Workspace, WorkspaceCommand};
use fm_settings::{Settings, SettingsStore};

use super::{LastActiveWorkspaceStore, WorkspaceError, WorkspaceRepository, WorkspaceService};
use crate::files::folder_views::{
    ViewMemoryHook, hook_for, memory_from_view, patch_to_restore, tab_view,
};

/// Where remembered folder views are kept: the shared settings and the store that persists them.
pub(crate) struct ViewMemory<'a> {
    pub(crate) settings: &'a Mutex<Settings>,
    pub(crate) store: &'a SettingsStore,
}

impl<R> WorkspaceService<R>
where
    R: WorkspaceRepository + LastActiveWorkspaceStore,
{
    /// Applies `command`, then remembers or restores the tab's folder view as it asks.
    ///
    /// Remembering is best effort: a failure to persist it never fails the view change itself.
    pub(crate) async fn apply_command_remembering_views(
        &self,
        command: WorkspaceCommand,
        memory: &ViewMemory<'_>,
    ) -> Result<Workspace, WorkspaceError> {
        let hook = hook_for(&command);
        let workspace = self.apply_command(command).await?;
        Ok(match hook {
            ViewMemoryHook::None => workspace,
            ViewMemoryHook::Remember { pane_id, tab_id } => {
                memory.remember(&workspace, pane_id, tab_id);
                workspace
            }
            ViewMemoryHook::Restore { pane_id, tab_id } => self
                .restore_remembered_view(memory, &workspace, pane_id, tab_id)
                .await
                .unwrap_or(workspace),
        })
    }

    /// Re-applies the remembered view of the folder a tab just navigated to, returning the
    /// updated workspace when the view actually changed.
    async fn restore_remembered_view(
        &self,
        memory: &ViewMemory<'_>,
        workspace: &Workspace,
        pane_id: PaneId,
        tab_id: TabId,
    ) -> Option<Workspace> {
        let (location, view) = tab_view(workspace, pane_id, tab_id)?;
        let patch = {
            let settings = memory
                .settings
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !settings.remember_folder_views {
                return None;
            }
            patch_to_restore(settings.folder_view(&location)?, &view)?
        };
        self.apply_command(WorkspaceCommand::UpdateView {
            workspace_id: workspace.id,
            pane_id,
            tab_id,
            patch,
            expected_revision: workspace.revision,
        })
        .await
        .ok()
    }
}

impl ViewMemory<'_> {
    /// Records the tab's current view as the remembered view of its folder.
    fn remember(&self, workspace: &Workspace, pane_id: PaneId, tab_id: TabId) {
        let Some((location, view)) = tab_view(workspace, pane_id, tab_id) else {
            return;
        };
        let mut settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        if !settings.remember_folder_views {
            return;
        }
        let memory = memory_from_view(location, &view);
        if settings.folder_views.first() == Some(&memory) {
            return;
        }
        settings.remember_folder_view(memory);
        if let Err(error) = self.store.save(&settings) {
            tracing::warn!(%error, "could not persist the remembered folder view");
        }
    }
}
