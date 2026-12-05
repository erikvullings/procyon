//! The `FileManagerService` capabilities for plugins.

use super::*;

impl FileManagerService {
    /// Lists every registered action (spec §18).
    #[must_use]
    pub fn list_actions(&self) -> Vec<ActionDescriptorDto> {
        let mut actions = self.action_invoker.list(&self.plugin_manager);
        actions.extend(
            self.plugin_manager
                .list_plugin_panels(self.runtime == RuntimeKindDto::Tauri)
                .into_iter()
                .map(Into::into),
        );
        actions.sort_by(|left, right| left.id.cmp(&right.id));
        actions
    }

    /// Lists discovered plugins, retaining malformed manifests as disabled records.
    #[must_use]
    pub fn list_plugins(&self) -> Vec<PluginDescriptorDto> {
        self.plugin_manager.list_plugins()
    }

    /// Resolves only the current file's enabled SPA contribution; the caller
    /// cannot supply an extension independent of the validated location.
    pub fn plugin_panel(
        &self,
        plugin_id: &str,
        action_id: &str,
        location: &fm_transport_dto::LocationDto,
    ) -> Result<crate::PluginPanel, ApplicationError> {
        if self.runtime != RuntimeKindDto::Tauri {
            return Err(ApplicationError::ActionUnavailable(ActionId::new(
                action_id.to_owned(),
            )));
        }
        let file_name = fm_domain::Location::from(location.clone())
            .name()
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        self.plugin_manager
            .plugin_panel(plugin_id, action_id, &file_name)
    }

    /// Overrides the bundled (read-only, shipped-with-the-app) plugin directory that
    /// construction set up as `$CARGO_MANIFEST_DIR/../../plugins` - a path baked in at compile
    /// time on whichever machine built the binary, meaningless once that binary runs anywhere
    /// else. Real hosts only learn their actual bundled-resources location once the app has
    /// finished initializing (Tauri's `resource_dir()`, resolved from a running `AppHandle`),
    /// so this exists to be called once, right after that resolves, rather than requiring the
    /// location up front. `fm-server` and every test that never calls this keep the
    /// compile-time default, which is exactly right for their own dev-source-checkout context.
    pub fn set_bundled_plugins_directory(&mut self, directory: std::path::PathBuf) {
        self.plugin_manager.set_bundled_plugins_directory(directory);
    }

    /// Reads one asset referenced by an enabled plugin's icon theme (task 0095), rejecting any
    /// path that is not exactly one of the theme's declared icon definitions and any path that
    /// escapes the plugin's own directory.
    pub fn plugin_icon_theme_asset(
        &self,
        plugin_id: &str,
        asset_path: &str,
    ) -> Result<String, ApplicationError> {
        self.plugin_manager
            .plugin_icon_theme_asset(plugin_id, asset_path)
    }

    /// Returns the bounded diagnostic log retained for one plugin (spec §19.4).
    pub fn plugin_logs(&self, plugin_id: &str) -> Result<Vec<PluginLogEntryDto>, ApplicationError> {
        self.plugin_manager.plugin_logs(plugin_id)
    }

    /// Renders one file with an enabled plugin's preview contribution (task 0142). Reads at most
    /// [`fm_plugin_runtime::PREVIEW_MAX_INPUT_BYTES`] from the start of the file; the plugin
    /// itself gets no filesystem authority.
    pub async fn render_plugin_preview(
        &self,
        plugin_id: &str,
        request: fm_transport_dto::RenderPluginPreviewRequestDto,
    ) -> Result<fm_transport_dto::PluginPreviewResultDto, ApplicationError> {
        let name = file_name_from_uri(&request.location.uri);
        let extension = file_extension(&name);
        self.plugin_manager
            .check_preview_claim(plugin_id, &extension)?;
        let chunk = content_streaming::read_file_range(
            &self.providers,
            ReadFileRangeRequestDto {
                location: request.location,
                offset: 0,
                length: fm_plugin_runtime::PREVIEW_MAX_INPUT_BYTES as u64,
            },
        )
        .await?;
        self.plugin_manager.render_plugin_preview(
            plugin_id,
            &name,
            &extension,
            &chunk.data,
            !chunk.eof,
        )
    }

    /// Persists a plugin enablement decision after confirming its manifest is valid.
    pub fn set_plugin_enabled(
        &self,
        plugin_id: String,
        enabled: bool,
    ) -> Result<(), ApplicationError> {
        self.plugin_manager.set_plugin_enabled(plugin_id, enabled)
    }

    /// Invokes a registered action, re-validating its context requirements
    /// server-side and delegating file-mutating actions to the operation
    /// engine (spec §18). Never panics: an unknown or unavailable action is
    /// reported as a typed [`ApplicationError`].
    pub fn invoke_action(
        &self,
        action_id: String,
        request: InvokeActionRequestDto,
        idempotency_key: Option<String>,
    ) -> Result<ActionResultDto, ApplicationError> {
        self.action_invoker.invoke(
            action_id,
            request,
            idempotency_key,
            &self.plugin_manager,
            &self.operations,
        )
    }

    /// Returns the preferences retained for an enabled SPA panel.
    pub fn plugin_panel_settings(&self, plugin_id: &str) -> Option<serde_json::Value> {
        self.plugin_manager.panel_settings(plugin_id)
    }

    /// Persists only host-validated, plugin-scoped panel preferences.
    pub fn save_plugin_panel_settings(
        &self,
        plugin_id: &str,
        value: serde_json::Value,
    ) -> Result<(), ApplicationError> {
        self.plugin_manager.save_panel_settings(plugin_id, value)
    }
}
