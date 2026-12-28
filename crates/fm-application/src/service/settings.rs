//! The `FileManagerService` capabilities for settings.

use super::*;

impl FileManagerService {
    /// The user's saved toolbar layout, or `None` while the shipped default applies.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] when the stored layout could not be read.
    pub fn get_toolbar_layout(&self) -> Result<Option<ToolbarLayoutDto>, ApplicationError> {
        Ok(self.toolbar_layout.get()?.map(|document| ToolbarLayoutDto {
            items: document.items.into_iter().map(Into::into).collect(),
            sidebar: document.sidebar.into_iter().map(Into::into).collect(),
        }))
    }

    /// Replaces the saved toolbar layout after validating it.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] for a layout outside the bounds or one that cannot be written.
    pub fn save_toolbar_layout(
        &self,
        layout: ToolbarLayoutDto,
    ) -> Result<ToolbarLayoutDto, ApplicationError> {
        let saved = self.toolbar_layout.save(
            layout.items.into_iter().map(Into::into).collect(),
            layout.sidebar.into_iter().map(Into::into).collect(),
        )?;
        Ok(ToolbarLayoutDto {
            items: saved.items.into_iter().map(Into::into).collect(),
            sidebar: saved.sidebar.into_iter().map(Into::into).collect(),
        })
    }

    /// Forgets the saved toolbar layout so the shipped default applies again.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] when the stored layout could not be removed.
    pub fn reset_toolbar_layout(&self) -> Result<(), ApplicationError> {
        Ok(self.toolbar_layout.reset()?)
    }

    /// Returns the current application-wide settings.
    pub fn get_settings(&self) -> SettingsDto {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        settings_to_dto(settings)
    }

    /// Atomically persists and returns a complete settings replacement.
    pub fn update_settings(&self, settings: SettingsDto) -> Result<SettingsDto, ApplicationError> {
        let mut settings = settings_from_dto(settings);
        settings
            .map
            .validate()
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        let mut current = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.mcp
            .validate_secret_references(&current.mcp_servers, &settings.mcp_servers)?;
        self.keep_backend_owned_settings(&mut settings, &current);
        self.settings_store
            .save(&settings)
            .map_err(|_| ApplicationError::Internal)?;
        self.mcp
            .follow_settings_change(&current.mcp_servers, &settings.mcp_servers);
        self.thumbnails.configure(
            settings.thumbnail_max_source_mib,
            settings.thumbnail_cache_mib,
        );
        *current = settings;
        Ok(settings_to_dto(current.clone()))
    }

    /// Carries over what the backend owns, so a client replaying an old settings document cannot
    /// wipe it: remembered folder views (task 0270), the notes folder (task 0337) and the
    /// settings of plugin panels that save their own.
    pub(super) fn keep_backend_owned_settings(&self, settings: &mut Settings, current: &Settings) {
        settings.folder_views = current.folder_views.clone();
        settings.notes_root = current.notes_root.clone();
        settings.notes_preferences = current.notes_preferences.clone();
        for (plugin_id, value) in &current.plugin_settings {
            if self.plugin_manager.owns_panel_settings(plugin_id) {
                settings
                    .plugin_settings
                    .insert(plugin_id.clone(), value.clone());
            }
        }
    }
}
