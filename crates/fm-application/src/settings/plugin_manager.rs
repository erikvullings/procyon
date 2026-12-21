//! Plugin lifecycle manager (task 0123).
//!
//! Manages plugin discovery, enable/disable lifecycle, icon asset serving,
//! log access, and action invocation.

use crate::rejection::{Rejection, reason};
use std::sync::{Arc, Mutex};

use std::path::PathBuf;

use fm_domain::{
    ActionContextRequirements, ActionDescriptor, ActionId, ActionSource, KeyChord, PluginId,
};
use fm_events::{
    BackendEventPayload, EventAudience, EventBus, NotificationLevelPayload, NotificationPayload,
    PluginPayload,
};
use fm_plugin_api::PreviewOutputKind;
use fm_plugin_api::{
    ActionContribution, IconThemeManifest, PluginManifest, PluginPermissions, SelectedEntryContext,
};
use fm_plugin_runtime::{PluginCancellation, PluginDiscovery, PluginRuntime, PreviewInput};
use fm_settings::Settings;
use fm_transport_dto::{
    ActionResultDto, PluginDescriptorDto, PluginLogEntryDto, PluginPermissionsDto,
    PluginPreviewDto, PluginPreviewKindDto, PluginPreviewResultDto, PluginSpaPanelDto,
};

use crate::error::ApplicationError;

pub(crate) struct PluginManager {
    plugins: PluginDiscovery,
    plugin_runtime: Arc<PluginRuntime>,
    settings: Arc<Mutex<Settings>>,
    settings_store: fm_settings::SettingsStore,
    events: EventBus,
    /// The agent-tool sources this manager registered, by source name and plugin version.
    agent_sources: Mutex<std::collections::BTreeMap<String, String>>,
}

/// A validated, enabled SPA contribution. The desktop host owns WebView creation
/// and must re-check this descriptor before serving assets or handling messages.
pub struct PluginPanel {
    /// Owning installed plugin.
    pub plugin_id: String,
    /// Label shown on the host-owned window.
    pub title: String,
    /// Canonical package root used to resolve assets.
    pub directory: PathBuf,
    /// HTML entrypoint relative to that package root.
    pub entrypoint: PathBuf,
    /// Whether the originally opened entry may be read.
    pub can_read_selected: bool,
    /// Whether the originally opened entry may be saved.
    pub can_write_selected: bool,
    /// Whether this panel may persist plugin-scoped preferences.
    pub can_store_settings: bool,
}

fn panel_native_clipboard_granted(manifest: &PluginManifest) -> bool {
    !cfg!(target_os = "macos")
        || (manifest.permissions.clipboard_read && manifest.permissions.clipboard_write)
}

impl PluginManager {
    pub(crate) fn panel_settings(&self, plugin_id: &str) -> Option<serde_json::Value> {
        self.settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .plugin_settings
            .get(plugin_id)
            .cloned()
    }

    pub(crate) fn owns_panel_settings(&self, plugin_id: &str) -> bool {
        self.plugins.discover().into_iter().any(|plugin| {
            plugin.is_valid()
                && plugin.id() == plugin_id
                && plugin.manifest.as_ref().is_some_and(|manifest| {
                    manifest.contributions.spa_panel.is_some()
                        && manifest.permissions.settings_storage
                })
        })
    }

    pub(crate) fn save_panel_settings(
        &self,
        plugin_id: &str,
        value: serde_json::Value,
    ) -> Result<(), ApplicationError> {
        let mut current = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut next = current.clone();
        next.plugin_settings.insert(plugin_id.to_owned(), value);
        self.settings_store
            .save(&next)
            .map_err(|_| ApplicationError::Internal)?;
        *current = next;
        Ok(())
    }

    pub(crate) fn new(
        plugins: PluginDiscovery,
        plugin_runtime: PluginRuntime,
        settings: Arc<Mutex<Settings>>,
        settings_store: fm_settings::SettingsStore,
        events: EventBus,
    ) -> Self {
        Self {
            plugins,
            plugin_runtime: Arc::new(plugin_runtime),
            settings,
            settings_store,
            events,
            agent_sources: Mutex::default(),
        }
    }

    /// Makes `sources` hold the agent tools of the enabled plugins (task 0387): registers a
    /// source for each plugin that declares some, and retires the ones whose plugin was disabled,
    /// removed or changed. Cheap when nothing changed, so a request may call it every time.
    pub(crate) fn sync_agent_tools(&self, sources: &sendril_agent::SourceRegistry) {
        let wanted: Vec<_> = self
            .enabled_plugin_manifests()
            .into_iter()
            .filter(|(manifest, _)| {
                manifest.contributions.agent_tools || manifest.contributions.agent_hooks
            })
            .collect();
        let mut registered = self
            .agent_sources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        crate::agent::plugin_agent_tools::sync(
            &self.plugin_runtime,
            sources,
            &mut registered,
            wanted,
        );
    }

    /// See [`crate::FileManagerService::set_bundled_plugins_directory`].
    pub(crate) fn set_bundled_plugins_directory(&mut self, directory: PathBuf) {
        self.plugins = self
            .plugins
            .clone()
            .with_replaced_bundled_directory(directory);
    }

    /// Manifests and directories of every plugin that is both valid and
    /// enabled. Shared by action listing and plugin action dispatch.
    fn enabled_plugin_manifests(&self) -> Vec<(PluginManifest, std::path::PathBuf)> {
        let enabled = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .enabled_plugins
            .clone();
        self.plugins
            .discover()
            .into_iter()
            .filter_map(|plugin| {
                let manifest = plugin.manifest?;
                enabled
                    .contains(&manifest.id)
                    .then_some((manifest, plugin.directory))
            })
            .collect()
    }

    pub(crate) fn plugin_panel(
        &self,
        plugin_id: &str,
        action_id: &str,
        file_name: &str,
    ) -> Result<PluginPanel, ApplicationError> {
        let (manifest, directory) = self
            .enabled_plugin_manifests()
            .into_iter()
            .find(|(manifest, _)| manifest.id == plugin_id)
            .ok_or(ApplicationError::NotFound)?;
        if self.plugin_runtime.disabled_reason(plugin_id).is_some() {
            return Err(ApplicationError::NotFound);
        }
        let panel = manifest
            .contributions
            .spa_panel
            .as_ref()
            .filter(|panel| panel.action_id == action_id)
            .ok_or(ApplicationError::NotFound)?;
        let extension = std::path::Path::new(file_name)
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !panel.extensions.is_empty() && !panel.extensions.contains(&extension) {
            return Err(ApplicationError::ActionUnavailable(ActionId::new(
                action_id.to_owned(),
            )));
        }
        if !manifest.permissions.selected_entry_content_read {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::PLUGIN_PERMISSION_DENIED,
                    "plugin permission denied: selected_entry_content_read",
                )
                .with("permission", "selected_entry_content_read"),
            ));
        }
        if !panel_native_clipboard_granted(&manifest) {
            return Err(ApplicationError::ActionUnavailable(ActionId::new(
                action_id.to_owned(),
            )));
        }
        Ok(PluginPanel {
            plugin_id: manifest.id,
            title: panel.title.clone(),
            directory,
            entrypoint: panel.entrypoint.clone(),
            can_read_selected: true,
            can_write_selected: manifest.permissions.selected_entry_content_write,
            can_store_settings: manifest.permissions.settings_storage,
        })
    }

    pub(crate) fn list_plugin_panels(&self, available: bool) -> Vec<ActionDescriptor> {
        self.enabled_plugin_manifests()
            .into_iter()
            .filter(|(manifest, _)| self.plugin_runtime.disabled_reason(&manifest.id).is_none())
            .filter_map(|(manifest, _)| {
                let panel_available = available && panel_native_clipboard_granted(&manifest);
                let panel = manifest.contributions.spa_panel?;
                let shortcut = panel.shortcut.as_deref().and_then(|shortcut| {
                    let parts = shortcut.split('+').collect::<Vec<_>>();
                    let key = parts.last()?.to_string();
                    Some(KeyChord {
                        key,
                        ctrl: parts[..parts.len() - 1].iter().any(|part| {
                            part.eq_ignore_ascii_case("cmd") || part.eq_ignore_ascii_case("ctrl")
                        }),
                        alt: parts[..parts.len() - 1]
                            .iter()
                            .any(|part| part.eq_ignore_ascii_case("alt")),
                        shift: parts[..parts.len() - 1]
                            .iter()
                            .any(|part| part.eq_ignore_ascii_case("shift")),
                        meta: false,
                    })
                });
                Some(ActionDescriptor {
                    id: ActionId::new(panel.action_id),
                    title: panel.title,
                    description: Some(manifest.description),
                    category: "plugin".to_owned(),
                    default_shortcuts: shortcut.into_iter().collect(),
                    context_requirements: ActionContextRequirements {
                        feature_available: panel_available,
                        ..ActionContextRequirements::none()
                    },
                    parameter_schema: None,
                    source: ActionSource::Plugin {
                        plugin_id: PluginId::new(manifest.id),
                    },
                })
            })
            .collect()
    }

    /// Finds an enabled plugin's action contribution by id, along with the
    /// manifest and directory needed to invoke it.
    pub(crate) fn find_plugin_action(
        &self,
        action_id: &ActionId,
    ) -> Option<(PluginManifest, std::path::PathBuf, ActionDescriptor)> {
        self.enabled_plugin_manifests()
            .into_iter()
            .find_map(|(manifest, directory)| {
                let contributions = self.plugin_runtime.actions(&manifest, &directory).ok()?;
                let action = contributions
                    .into_iter()
                    .find(|action| action.id == action_id.as_str())?;
                let descriptor = plugin_action_descriptor(&manifest, action);
                Some((manifest, directory, descriptor))
            })
    }

    /// Runs a plugin's `invoke(action_id)` entrypoint with the caller-supplied
    /// selection.
    pub(crate) fn invoke_plugin_action(
        &self,
        action_id: &ActionId,
        manifest: &PluginManifest,
        directory: &std::path::Path,
        parameters: Option<serde_json::Value>,
    ) -> Result<ActionResultDto, ApplicationError> {
        let selection = parameters
            .map(serde_json::from_value::<PluginActionParametersDto>)
            .transpose()
            .map_err(|error| {
                ApplicationError::InvalidRequest(format!("invalid action parameters: {error}"))
            })?
            .unwrap_or_default()
            .selected_entries;

        match self
            .plugin_runtime
            .invoke_action(manifest, directory, action_id.as_str(), &selection)
        {
            Ok(outcome) => {
                if outcome.clipboard_text.is_some() {
                    self.events.publish(
                        EventAudience::Global,
                        BackendEventPayload::NotificationCreated {
                            notification: NotificationPayload::new(
                                NotificationLevelPayload::Info,
                                "Copied to clipboard.",
                            )
                            .with_code(fm_events::notification_codes::CLIPBOARD_COPIED),
                        },
                    );
                }
                Ok(ActionResultDto {
                    action_id: action_id.as_str().to_owned(),
                    invoked: true,
                    operation_id: None,
                    clipboard_text: outcome.clipboard_text,
                })
            }
            Err(error) => Err(ApplicationError::from(
                Rejection::new(
                    reason::PLUGIN_ACTION_FAILED,
                    format!("plugin action {action_id:?} failed: {error}"),
                )
                .with("action", action_id.as_str())
                .with("detail", &error),
            )),
        }
    }

    /// Returns all plugin actions from enabled plugins along with the
    /// manifest and directory needed for invocation, publishing isolation
    /// warnings for plugins that fail to load.
    pub(crate) fn list_plugin_actions(&self) -> Vec<(ActionDescriptor, PluginManifest, PathBuf)> {
        let mut actions = Vec::new();
        for (manifest, directory) in self.enabled_plugin_manifests() {
            match self.plugin_runtime.actions(&manifest, &directory) {
                Ok(contributions) => actions.extend(contributions.into_iter().map(|action| {
                    (
                        plugin_action_descriptor(&manifest, action),
                        manifest.clone(),
                        directory.clone(),
                    )
                })),
                Err(error) => {
                    self.events.publish(
                        EventAudience::Global,
                        BackendEventPayload::NotificationCreated {
                            notification: NotificationPayload::new(
                                NotificationLevelPayload::Warning,
                                format!("Plugin {} was isolated: {error}", manifest.id),
                            )
                            .with_code(fm_events::notification_codes::PLUGIN_ISOLATED)
                            .with_param("plugin", &manifest.id)
                            .with_param("detail", &error),
                        },
                    );
                }
            }
        }
        actions
    }

    /// Templates contributed by enabled, valid plugins for "New file from template" (task 0312).
    pub(crate) fn plugin_file_templates(&self) -> Vec<fm_transport_dto::FileTemplateEntryDto> {
        let enabled = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .enabled_plugins
            .clone();
        self.plugins
            .discover()
            .into_iter()
            .filter(|plugin| {
                plugin.is_valid()
                    && enabled.contains(&plugin.id())
                    && self.plugin_runtime.disabled_reason(&plugin.id()).is_none()
            })
            .flat_map(|plugin| {
                let plugin_id = plugin.id();
                let plugin_name = plugin
                    .manifest
                    .as_ref()
                    .map(|manifest| manifest.name.clone())
                    .unwrap_or_else(|| plugin_id.clone());
                plugin.file_templates.into_iter().map(move |template| {
                    fm_transport_dto::FileTemplateEntryDto {
                        id: format!("plugin:{plugin_id}:{}", template.id),
                        label: template.label,
                        file_name: template.file_name,
                        body: template.body,
                        source: fm_transport_dto::FileTemplateSourceDto::Plugin,
                        source_name: Some(plugin_name.clone()),
                        open_in_editor: true,
                    }
                })
            })
            .collect()
    }

    /// Lists discovered plugins, retaining malformed manifests as disabled records.
    pub(crate) fn list_plugins(&self) -> Vec<PluginDescriptorDto> {
        let enabled = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .enabled_plugins
            .clone();
        self.plugins
            .discover()
            .into_iter()
            .map(|plugin| {
                let id = plugin.id();
                let (name, version, description) = plugin.manifest.as_ref().map_or_else(
                    || (id.clone(), String::new(), String::new()),
                    |manifest| {
                        (
                            manifest.name.clone(),
                            manifest.version.clone(),
                            manifest.description.clone(),
                        )
                    },
                );
                let columns =
                    if plugin.is_valid() && enabled.contains(&id) {
                        match plugin.manifest.as_ref().map(|manifest| {
                            self.plugin_runtime.columns(manifest, &plugin.directory)
                        }) {
                            Some(Ok(cols)) => cols
                                .into_iter()
                                .map(|column| fm_transport_dto::PluginColumnDto {
                                    id: column.id,
                                    title: column.title,
                                })
                                .collect(),
                            Some(Err(error)) => {
                                self.events.publish(
                                    EventAudience::Global,
                                    BackendEventPayload::NotificationCreated {
                                        notification: NotificationPayload::new(
                                            NotificationLevelPayload::Warning,
                                            format!("Plugin {id} was isolated: {error}"),
                                        )
                                        .with_code(fm_events::notification_codes::PLUGIN_ISOLATED)
                                        .with_param("plugin", &id)
                                        .with_param("detail", &error),
                                    },
                                );
                                Vec::new()
                            }
                            None => Vec::new(),
                        }
                    } else {
                        Vec::new()
                    };
                let runtime_diagnostic = self.plugin_runtime.disabled_reason(&id);
                let permissions = plugin
                    .manifest
                    .as_ref()
                    .map(|manifest| plugin_permissions_dto(&manifest.permissions))
                    .unwrap_or_default();
                let is_enabled =
                    plugin.is_valid() && enabled.contains(&id) && runtime_diagnostic.is_none();
                let icon_theme = if plugin.is_valid() {
                    plugin.icon_theme.as_ref().map(plugin_icon_theme_dto)
                } else {
                    None
                };
                PluginDescriptorDto {
                    enabled: is_enabled,
                    id,
                    name,
                    version,
                    description,
                    diagnostic: plugin.diagnostic.or(runtime_diagnostic),
                    columns,
                    permissions,
                    icon_theme,
                    preview: plugin
                        .manifest
                        .as_ref()
                        .filter(|_| is_enabled)
                        .and_then(|manifest| manifest.contributions.preview.as_ref())
                        .map(|preview| PluginPreviewDto {
                            extensions: preview.extensions.clone(),
                        }),
                    spa_panel: plugin.manifest.as_ref().and_then(|manifest| {
                        manifest
                            .contributions
                            .spa_panel
                            .as_ref()
                            .map(|panel| PluginSpaPanelDto {
                                action_id: panel.action_id.clone(),
                                extensions: panel.extensions.clone(),
                            })
                    }),
                }
            })
            .collect()
    }

    /// Whether `plugin_id` is an enabled plugin that claims `extension`. Checked before any file
    /// I/O so requests for unknown, disabled or non-claiming plugins never touch a provider.
    pub(crate) fn check_preview_claim(
        &self,
        plugin_id: &str,
        extension: &str,
    ) -> Result<(), ApplicationError> {
        let (manifest, _) = self
            .enabled_plugin_manifests()
            .into_iter()
            .find(|(manifest, _)| manifest.id == plugin_id)
            .ok_or(ApplicationError::NotFound)?;
        let claims = manifest
            .contributions
            .preview
            .as_ref()
            .is_some_and(|preview| preview.extensions.iter().any(|ext| ext == extension));
        claims.then_some(()).ok_or_else(|| {
            ApplicationError::from(
                Rejection::new(
                    reason::PLUGIN_NO_PREVIEW,
                    format!("plugin {plugin_id} does not preview .{extension} files"),
                )
                .with("plugin", plugin_id)
                .with("extension", extension),
            )
        })
    }

    /// Renders `content` (a bounded file prefix) with an enabled plugin's `preview` function
    /// (task 0142). The plugin must be enabled and claim `extension`; failures are isolated by
    /// the runtime exactly like action and column failures.
    pub(crate) fn render_plugin_preview(
        &self,
        plugin_id: &str,
        name: &str,
        extension: &str,
        content: &[u8],
        truncated: bool,
    ) -> Result<PluginPreviewResultDto, ApplicationError> {
        let (manifest, directory) = self
            .enabled_plugin_manifests()
            .into_iter()
            .find(|(manifest, _)| manifest.id == plugin_id)
            .ok_or(ApplicationError::NotFound)?;
        let output = self
            .plugin_runtime
            .render_preview(
                &manifest,
                &directory,
                &PreviewInput {
                    name,
                    extension,
                    content,
                    truncated,
                },
                &PluginCancellation::default(),
            )
            .map_err(|error| {
                ApplicationError::from(
                    Rejection::new(
                        reason::PLUGIN_PREVIEW_FAILED,
                        format!("plugin preview failed: {error}"),
                    )
                    .with("detail", &error),
                )
            })?;
        Ok(PluginPreviewResultDto {
            kind: match output.kind {
                PreviewOutputKind::Text => PluginPreviewKindDto::Text,
                PreviewOutputKind::Html => PluginPreviewKindDto::Html,
            },
            body: output.body,
            truncated,
        })
    }

    /// Reads one asset referenced by an enabled plugin's icon theme,
    /// rejecting any path that escapes the plugin's directory.
    pub(crate) fn plugin_icon_theme_asset(
        &self,
        plugin_id: &str,
        asset_path: &str,
    ) -> Result<String, ApplicationError> {
        let enabled = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .enabled_plugins
            .clone();
        let plugin = self
            .plugins
            .discover()
            .into_iter()
            .find(|plugin| plugin.is_valid() && plugin.id() == plugin_id)
            .filter(|_plugin| enabled.iter().any(|id| id == plugin_id))
            .ok_or(ApplicationError::NotFound)?;
        let icon_theme = plugin
            .icon_theme
            .as_ref()
            .ok_or(ApplicationError::NotFound)?;
        let is_declared = icon_theme
            .icon_definitions
            .values()
            .any(|definition| definition.icon_path.to_string_lossy() == asset_path);
        if !is_declared {
            return Err(ApplicationError::NotFound);
        }
        let resolved = fm_plugin_runtime::resolve_plugin_asset(
            &plugin.directory,
            std::path::Path::new(asset_path),
        )
        .ok_or(ApplicationError::NotFound)?;
        std::fs::read_to_string(&resolved)
            .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))
    }

    /// Returns the bounded diagnostic log retained for one plugin.
    pub(crate) fn plugin_logs(
        &self,
        plugin_id: &str,
    ) -> Result<Vec<PluginLogEntryDto>, ApplicationError> {
        let exists = self
            .plugins
            .discover()
            .into_iter()
            .any(|plugin| plugin.id() == plugin_id);
        if !exists {
            return Err(ApplicationError::NotFound);
        }
        Ok(self
            .plugin_runtime
            .logs(plugin_id)
            .into_iter()
            .map(|entry| PluginLogEntryDto {
                message: entry.message,
            })
            .collect())
    }

    /// Persists a plugin enablement decision after confirming its manifest is valid.
    pub(crate) fn set_plugin_enabled(
        &self,
        plugin_id: String,
        enabled: bool,
    ) -> Result<(), ApplicationError> {
        let plugin = self
            .plugins
            .discover()
            .into_iter()
            .find(|plugin| plugin.is_valid() && plugin.id() == plugin_id);
        let Some(plugin) = plugin else {
            return Err(ApplicationError::NotFound);
        };
        let manifest = plugin
            .manifest
            .as_ref()
            .expect("validated plugin has a manifest");
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings.enabled_plugins.retain(|id| id != &plugin_id);
        if enabled {
            self.plugin_runtime.reenable(&plugin_id);
            settings.enabled_plugins.push(plugin_id.clone());
            settings.enabled_plugins.sort();
        }
        self.settings_store
            .save(&settings)
            .map_err(|_| ApplicationError::Internal)?;
        self.events.publish(
            EventAudience::Global,
            BackendEventPayload::PluginChanged {
                plugin: PluginPayload {
                    id: PluginId::new(plugin_id),
                    name: manifest.name.clone(),
                    version: manifest.version.clone(),
                    enabled,
                },
            },
        );
        Ok(())
    }
}

/// Projects a manifest's declared capability grants into the wire DTO.
fn plugin_permissions_dto(permissions: &PluginPermissions) -> PluginPermissionsDto {
    PluginPermissionsDto {
        selected_entry_metadata: permissions.selected_entry_metadata,
        selected_entry_content_read: permissions.selected_entry_content_read,
        selected_entry_content_write: permissions.selected_entry_content_write,
        filesystem_read: permissions
            .filesystem_read
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        filesystem_write: permissions
            .filesystem_write
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        clipboard_read: permissions.clipboard_read,
        clipboard_write: permissions.clipboard_write,
        network: permissions.network.clone(),
        process_spawn: permissions.process_spawn,
        notifications: permissions.notifications,
        settings_storage: permissions.settings_storage,
    }
}

/// Projects a plugin's parsed icon-theme.json into the wire DTO.
fn plugin_icon_theme_dto(icon_theme: &IconThemeManifest) -> fm_transport_dto::PluginIconThemeDto {
    fm_transport_dto::PluginIconThemeDto {
        icon_definitions: icon_theme
            .icon_definitions
            .iter()
            .map(|(key, definition)| {
                (
                    key.clone(),
                    fm_transport_dto::PluginIconDefinitionDto {
                        icon_path: definition.icon_path.to_string_lossy().into_owned(),
                    },
                )
            })
            .collect(),
        file: icon_theme.file.clone(),
        folder: icon_theme.folder.clone(),
        symlink: icon_theme.symlink.clone(),
        file_extensions: icon_theme.file_extensions.clone(),
        file_names: icon_theme.file_names.clone(),
        folder_names: icon_theme.folder_names.clone(),
        folder_names_expanded: icon_theme.folder_names_expanded.clone(),
        mime_prefixes: icon_theme.mime_prefixes.clone(),
    }
}

/// Builds an [`ActionDescriptor`] for a plugin's declared action contribution.
fn plugin_action_descriptor(
    manifest: &PluginManifest,
    action: ActionContribution,
) -> ActionDescriptor {
    let context_requirements = if action.requires_single_selection {
        ActionContextRequirements::single_selection()
    } else {
        ActionContextRequirements::none()
    };
    ActionDescriptor {
        id: ActionId::new(action.id),
        title: action.title,
        description: Some(action.description),
        category: "plugin".to_owned(),
        default_shortcuts: Vec::new(),
        context_requirements,
        parameter_schema: None,
        source: ActionSource::Plugin {
            plugin_id: PluginId::new(manifest.id.clone()),
        },
    }
}

/// Invocation parameters a caller supplies for a plugin action that needs
/// the current selection's metadata.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginActionParametersDto {
    #[serde(default)]
    selected_entries: Vec<SelectedEntryContext>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager(dir: &tempfile::TempDir) -> (std::path::PathBuf, PluginManager) {
        let settings_dir = dir.path().join("settings");
        std::fs::create_dir_all(&settings_dir).expect("create settings dir");
        let plugins_dir = settings_dir.join("plugins");
        let events = EventBus::default();
        let settings_store = fm_settings::SettingsStore::new(&settings_dir);
        let settings = Arc::new(Mutex::new(Settings::default()));
        let plugins = PluginDiscovery::new(&plugins_dir);
        let plugin_runtime = PluginRuntime::default();
        (
            plugins_dir.clone(),
            PluginManager::new(plugins, plugin_runtime, settings, settings_store, events),
        )
    }

    fn write_preview_plugin(plugins_dir: &std::path::Path, lua: &str) {
        let plugin = plugins_dir.join("preview-plugin");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='test.preview'\nname='Preview'\nversion='1'\napi_version='1'\ndescription='Preview plugin'\nentrypoint='plugin.lua'\n[permissions]\nselected_entry_content_read=true\n[contributions.preview]\nextensions=['demo']",
        )
        .expect("manifest");
        std::fs::write(plugin.join("plugin.lua"), lua).expect("script");
    }

    #[test]
    fn preview_is_listed_and_rendered_only_for_an_enabled_plugin() {
        let (plugins_dir, manager) = manager(&tempfile::tempdir().expect("temp dir"));
        write_preview_plugin(
            &plugins_dir,
            "return { preview = function(f) return { kind = 'text', body = f.name .. '|' .. f.content } end }",
        );
        let listed = |manager: &PluginManager| {
            manager
                .list_plugins()
                .into_iter()
                .find(|plugin| plugin.id == "test.preview")
                .and_then(|plugin| plugin.preview)
        };

        assert!(
            listed(&manager).is_none(),
            "disabled plugins advertise nothing"
        );
        assert!(matches!(
            manager.render_plugin_preview("test.preview", "a.demo", "demo", b"x", false),
            Err(ApplicationError::NotFound)
        ));

        manager
            .set_plugin_enabled("test.preview".to_owned(), true)
            .expect("enable");
        assert_eq!(listed(&manager).expect("preview").extensions, ["demo"]);
        let result = manager
            .render_plugin_preview("test.preview", "a.demo", "demo", b"hi", true)
            .expect("render");
        assert_eq!(result.body, "a.demo|hi");
        assert_eq!(result.kind, PluginPreviewKindDto::Text);
        assert!(result.truncated);
    }

    #[test]
    fn preview_failure_is_a_typed_error_not_a_crash() {
        let (plugins_dir, manager) = manager(&tempfile::tempdir().expect("temp dir"));
        write_preview_plugin(
            &plugins_dir,
            "return { preview = function() error('boom') end }",
        );
        manager
            .set_plugin_enabled("test.preview".to_owned(), true)
            .expect("enable");
        assert!(matches!(
            manager.render_plugin_preview("test.preview", "a.demo", "demo", b"x", false),
            Err(ApplicationError::Rejected(rejection)) if rejection.message.contains("boom")
        ));
        assert!(matches!(
            manager.render_plugin_preview("test.preview", "a.other", "other", b"x", false),
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
        assert!(manager.check_preview_claim("test.preview", "demo").is_ok());
        assert!(matches!(
            manager.check_preview_claim("test.preview", "other"),
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
        assert!(matches!(
            manager.check_preview_claim("missing", "demo"),
            Err(ApplicationError::NotFound)
        ));
    }

    #[test]
    fn set_plugin_enabled_persists_to_settings() {
        let (plugins_dir, manager) = manager(&tempfile::tempdir().expect("temp dir"));
        let plugin = plugins_dir.join("test-plugin");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='test.plugin'\nname='Test'\nversion='1'\napi_version='1'\ndescription='Test plugin'\nentrypoint='plugin.lua'",
        )
        .expect("manifest");
        std::fs::write(plugin.join("plugin.lua"), "return {}").expect("script");

        manager
            .set_plugin_enabled("test.plugin".to_owned(), true)
            .expect("enable must succeed");

        let plugins = manager.list_plugins();
        assert!(plugins.iter().any(|p| p.enabled && p.id == "test.plugin"));
    }

    #[test]
    fn panel_preferences_survive_a_new_settings_store() {
        let directory = tempfile::tempdir().expect("temp dir");
        let (_, manager) = manager(&directory);
        let preferences = serde_json::json!({"precision": 2, "removeTspan": false});
        manager
            .save_panel_settings("procyon.svgo", preferences.clone())
            .expect("persist preferences");
        assert_eq!(
            manager.panel_settings("procyon.svgo"),
            Some(preferences.clone())
        );
        let loaded = fm_settings::SettingsStore::new(directory.path().join("settings"))
            .load()
            .expect("reload settings");
        assert_eq!(
            loaded.settings.plugin_settings.get("procyon.svgo"),
            Some(&preferences)
        );
    }

    #[test]
    fn plugin_logs_reports_not_found_for_undiscovered_plugin() {
        let (_plugins_dir, manager) = manager(&tempfile::tempdir().expect("temp dir"));
        let error = manager
            .plugin_logs("unknown.plugin")
            .expect_err("unknown plugin must be reported as not found");
        assert!(matches!(error, ApplicationError::NotFound));
    }

    #[test]
    fn plugin_icon_theme_asset_reports_not_found_for_unknown_plugin() {
        let (_plugins_dir, manager) = manager(&tempfile::tempdir().expect("temp dir"));
        let error = manager
            .plugin_icon_theme_asset("unknown.plugin", "icons/test.svg")
            .expect_err("unknown plugin must be reported as not found");
        assert!(matches!(error, ApplicationError::NotFound));
    }

    #[test]
    fn panel_requires_enabled_plugin_matching_action_svg_and_content_grants() {
        let root = tempfile::tempdir().expect("temp dir");
        let (plugins_dir, manager) = manager(&root);
        let plugin = plugins_dir.join("svg-editor");
        std::fs::create_dir_all(plugin.join("dist")).expect("plugin directory");
        std::fs::write(plugin.join("dist/index.html"), "<html></html>").expect("panel asset");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='example.svg'\nname='SVG'\nversion='1'\napi_version='1'\ndescription='SVG editor'\n\
             [permissions]\nselected_entry_content_read=true\nselected_entry_content_write=true\n\
             clipboard_read=true\nclipboard_write=true\n\
             [contributions.spa_panel]\nentrypoint='dist/index.html'\naction_id='example.svg.edit'\n\
             title='Edit SVG'\nshortcut='Cmd+F4'\nextensions=['svg']",
        )
        .expect("manifest");
        assert!(matches!(
            manager.plugin_panel("example.svg", "example.svg.edit", "logo.svg"),
            Err(ApplicationError::NotFound)
        ));
        manager
            .set_plugin_enabled("example.svg".to_owned(), true)
            .expect("enable");

        let panel = manager
            .plugin_panel("example.svg", "example.svg.edit", "logo.svg")
            .expect("matching SVG editor");
        assert_eq!(panel.entrypoint, std::path::Path::new("dist/index.html"));
        assert!(panel.can_read_selected && panel.can_write_selected);
        assert!(matches!(
            manager.plugin_panel("example.svg", "example.svg.edit", "logo.png"),
            Err(ApplicationError::ActionUnavailable(_))
        ));
        assert!(matches!(
            manager.plugin_panel("example.svg", "example.svg.other", "logo.svg"),
            Err(ApplicationError::NotFound)
        ));
        assert!(
            manager
                .list_plugin_panels(true)
                .iter()
                .any(|action| action.id.as_str() == "example.svg.edit"
                    && action.context_requirements.feature_available)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_panels_require_both_native_clipboard_grants() {
        let root = tempfile::tempdir().expect("temp dir");
        let (plugins_dir, manager) = manager(&root);
        for (id, grants) in [
            ("no-clipboard", ""),
            ("read-only", "clipboard_read=true\n"),
            ("write-only", "clipboard_write=true\n"),
        ] {
            let plugin = plugins_dir.join(id);
            std::fs::create_dir_all(plugin.join("dist")).expect("plugin directory");
            std::fs::write(plugin.join("dist/index.html"), "<html></html>").expect("panel asset");
            std::fs::write(
                plugin.join("plugin.toml"),
                format!(
                    "id='example.{id}'\nname='{id}'\nversion='1'\napi_version='1'\n\
                     description='SVG editor'\n[permissions]\nselected_entry_content_read=true\n\
                     selected_entry_content_write=true\n{grants}\
                     [contributions.spa_panel]\nentrypoint='dist/index.html'\n\
                     action_id='example.{id}.edit'\ntitle='Edit SVG'\nextensions=['svg']"
                ),
            )
            .expect("manifest");
            manager
                .set_plugin_enabled(format!("example.{id}"), true)
                .expect("enable");
            assert!(matches!(
                manager.plugin_panel(
                    &format!("example.{id}"),
                    &format!("example.{id}.edit"),
                    "logo.svg"
                ),
                Err(ApplicationError::ActionUnavailable(_))
            ));
            assert!(manager.list_plugin_panels(true).iter().any(|action| {
                action.id.as_str() == format!("example.{id}.edit")
                    && !action.context_requirements.feature_available
            }));
        }
    }

    #[test]
    fn panel_denies_selected_file_content_without_read_grant() {
        let root = tempfile::tempdir().expect("temp dir");
        let (plugins_dir, manager) = manager(&root);
        let plugin = plugins_dir.join("svg-editor");
        std::fs::create_dir_all(plugin.join("dist")).expect("plugin directory");
        std::fs::write(plugin.join("dist/index.html"), "<html></html>").expect("panel asset");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='example.svg'\nname='SVG'\nversion='1'\napi_version='1'\ndescription='SVG editor'\n\
             [contributions.spa_panel]\nentrypoint='dist/index.html'\naction_id='example.svg.edit'\n\
             title='Edit SVG'\nextensions=['svg']",
        )
        .expect("manifest");
        manager
            .set_plugin_enabled("example.svg".to_owned(), true)
            .expect("enable");
        assert!(matches!(
            manager.plugin_panel("example.svg", "example.svg.edit", "logo.svg"),
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
    }

    #[test]
    fn bundled_svgo_panel_and_javascript_sample_are_discoverable() {
        let root = tempfile::tempdir().expect("temp dir");
        let (_plugins_dir, mut manager) = manager(&root);
        manager.set_bundled_plugins_directory(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"),
        );
        for id in ["procyon.svgo", "sample.js-svg-uri"] {
            let plugin = manager
                .list_plugins()
                .into_iter()
                .find(|plugin| plugin.id == id)
                .expect("bundled plugin");
            assert!(plugin.diagnostic.is_none(), "{id}: {:?}", plugin.diagnostic);
            manager
                .set_plugin_enabled(id.to_owned(), true)
                .expect("enable");
        }
        let panel = manager
            .plugin_panel("procyon.svgo", "procyon.svgo.open", "image.svg")
            .expect("bundled SVG editor");
        assert!(panel.can_read_selected && panel.can_write_selected);
        assert!(panel.can_store_settings);
        let svgo = manager
            .list_plugins()
            .into_iter()
            .find(|plugin| plugin.id == "procyon.svgo")
            .expect("SVGO descriptor");
        assert!(svgo.permissions.clipboard_read && svgo.permissions.clipboard_write);
        assert!(panel.directory.join(&panel.entrypoint).is_file());
        assert!(
            manager
                .list_plugin_actions()
                .iter()
                .any(|(action, _, _)| action.id.as_str() == "sample.js-svg-uri.copy")
        );
        let action_id = ActionId::new("sample.js-svg-uri.copy");
        let (manifest, directory, _) = manager
            .find_plugin_action(&action_id)
            .expect("bundled JavaScript action");
        let outcome = manager
            .invoke_plugin_action(
                &action_id,
                &manifest,
                &directory,
                Some(serde_json::json!({
                    "selectedEntries": [{"name": "drawing.svg", "uri": "file:///drawing.svg"}]
                })),
            )
            .expect("sandboxed action invocation");
        assert_eq!(
            outcome.clipboard_text.as_deref(),
            Some("file:///drawing.svg")
        );
    }
}
