//! The contract plugins are written against (task 0053).
//!
//! Deliberately free of unstable Rust ABI types so that plugins can later be
//! isolated in WebAssembly without changing the interface they see.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The only plugin ABI revision accepted by this release.
pub const API_VERSION: &str = "1";

/// Execution language for code contributions; legacy manifests use Lua.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginRuntimeKind {
    /// Restricted Lua VM.
    #[default]
    Lua,
    /// Embedded, sandboxed JavaScript VM (not Node.js).
    Javascript,
}

/// A versioned plugin manifest, read from `plugin.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    /// Stable, reverse-domain-style plugin identifier.
    pub id: String,
    /// Display name shown to users.
    pub name: String,
    /// Plugin package version.
    pub version: String,
    /// Version of this stable plugin API.
    pub api_version: String,
    /// User-facing description.
    pub description: String,
    /// Code execution runtime, independent of the declared contributions.
    #[serde(default)]
    pub runtime: PluginRuntimeKind,
    /// Plugin entrypoint relative to the manifest directory. Required only when
    /// `contributions.actions` or `contributions.columns` is set — a plugin that
    /// contributes only an icon theme runs no code and needs no entrypoint.
    #[serde(default)]
    pub entrypoint: Option<PathBuf>,
    /// Explicit capability grants; omitted capabilities are denied.
    #[serde(default)]
    pub permissions: PluginPermissions,
    /// Declarative contributions, including an optional isolated SPA panel.
    #[serde(default)]
    pub contributions: PluginContributions,
}

impl PluginManifest {
    /// Parses and validates a manifest document.
    pub fn parse(source: &str) -> Result<Self, ManifestError> {
        let manifest: Self = toml::from_str(source).map_err(ManifestError::Toml)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates stable schema invariants after deserialization.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.id.trim().is_empty() || self.id.contains(char::is_whitespace) {
            return Err(ManifestError::InvalidField("id"));
        }
        if self.name.trim().is_empty()
            || self.version.trim().is_empty()
            || self.description.trim().is_empty()
        {
            return Err(ManifestError::InvalidField(
                "name, version, and description",
            ));
        }
        if self.api_version != API_VERSION {
            return Err(ManifestError::UnsupportedApiVersion(
                self.api_version.clone(),
            ));
        }
        let runs_code = self.contributions.actions
            || self.contributions.columns
            || self.contributions.agent_tools
            || self.contributions.agent_hooks
            || self.contributions.preview.is_some();
        match &self.entrypoint {
            Some(entrypoint) if !is_safe_plugin_path(entrypoint) => {
                return Err(ManifestError::InvalidField("entrypoint"));
            }
            None if runs_code => return Err(ManifestError::InvalidField("entrypoint")),
            _ => {}
        }
        if let Some(panel) = &self.contributions.spa_panel {
            if !is_safe_plugin_path(&panel.entrypoint)
                || panel
                    .entrypoint
                    .extension()
                    .is_none_or(|extension| extension != "html")
            {
                return Err(ManifestError::InvalidField(
                    "contributions.spa_panel.entrypoint",
                ));
            }
            let Some(suffix) = panel.action_id.strip_prefix(&format!("{}.", self.id)) else {
                return Err(ManifestError::InvalidField(
                    "contributions.spa_panel.action_id",
                ));
            };
            if suffix.is_empty()
                || !suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
            {
                return Err(ManifestError::InvalidField(
                    "contributions.spa_panel.action_id",
                ));
            }
            if panel.title.trim().is_empty() {
                return Err(ManifestError::InvalidField("contributions.spa_panel.title"));
            }
            if panel.shortcut.as_ref().is_some_and(|shortcut| {
                shortcut.is_empty()
                    || shortcut.len() > 64
                    || !shortcut.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'_')
                    })
            }) {
                return Err(ManifestError::InvalidField(
                    "contributions.spa_panel.shortcut",
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            if panel.extensions.iter().any(|extension| {
                extension.is_empty()
                    || !extension
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
                    || !seen.insert(extension)
            }) {
                return Err(ManifestError::InvalidField(
                    "contributions.spa_panel.extensions",
                ));
            }
        }
        if (self.contributions.agent_tools || self.contributions.agent_hooks)
            && self.runtime != PluginRuntimeKind::Lua
        {
            return Err(ManifestError::InvalidField("contributions.agent_tools"));
        }
        if let Some(preview) = &self.contributions.preview {
            if self.runtime != PluginRuntimeKind::Lua {
                return Err(ManifestError::InvalidField("contributions.preview"));
            }
            self.permissions
                .require(Permission::SelectedEntryContentRead)
                .map_err(|_| {
                    ManifestError::InvalidField("permissions.selected_entry_content_read")
                })?;
            let mut seen = std::collections::BTreeSet::new();
            if preview.extensions.is_empty()
                || preview.extensions.iter().any(|extension| {
                    extension.is_empty()
                        || !extension
                            .bytes()
                            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
                        || !seen.insert(extension)
                })
            {
                return Err(ManifestError::InvalidField(
                    "contributions.preview.extensions",
                ));
            }
        }
        Ok(())
    }
}

/// Manifest parsing or validation failure.
#[derive(Debug, Error)]
pub enum ManifestError {
    /// The TOML does not conform to the versioned schema.
    #[error("invalid plugin manifest: {0}")]
    Toml(#[source] toml::de::Error),
    /// The manifest declares an API revision this host does not support.
    #[error("unsupported plugin api_version {0:?}; supported version is {API_VERSION:?}")]
    UnsupportedApiVersion(String),
    /// A required field is empty or unsafe.
    #[error("invalid plugin manifest field: {0}")]
    InvalidField(&'static str),
}

/// Explicit plugin permission grants. Every field defaults to denial.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginPermissions {
    /// Allows metadata for the current selection.
    pub selected_entry_metadata: bool,
    /// Allows bounded content reads for the current selection.
    pub selected_entry_content_read: bool,
    /// Allows bounded writes to the selected entry through a reviewed host bridge.
    pub selected_entry_content_write: bool,
    /// Roots the plugin may read from.
    pub filesystem_read: Vec<PathBuf>,
    /// Roots the plugin may write to.
    pub filesystem_write: Vec<PathBuf>,
    /// Allows reading from the clipboard.
    pub clipboard_read: bool,
    /// Allows writing to the clipboard.
    pub clipboard_write: bool,
    /// Network host allow-list.
    pub network: Vec<String>,
    /// Allows process spawning through a future restricted host service.
    pub process_spawn: bool,
    /// Allows non-blocking host notifications.
    pub notifications: bool,
    /// Allows non-secret settings storage under the plugin's identifier.
    pub settings_storage: bool,
}

/// A host operation guarded by the manifest permission model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Selected-entry metadata.
    SelectedEntryMetadata,
    /// Selected-entry content.
    SelectedEntryContentRead,
    /// Selected-entry content writes.
    SelectedEntryContentWrite,
    /// Filesystem reads.
    FilesystemRead,
    /// Filesystem writes.
    FilesystemWrite,
    /// Clipboard reads.
    ClipboardRead,
    /// Clipboard writes.
    ClipboardWrite,
    /// Network requests.
    Network,
    /// Process execution.
    ProcessSpawn,
    /// Host notifications.
    Notifications,
    /// Plugin settings storage.
    SettingsStorage,
}

/// A typed, safe denial returned by the host boundary.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("plugin permission denied: {permission:?}")]
pub struct PermissionDenied {
    /// The capability that was not granted.
    pub permission: Permission,
}

impl PluginPermissions {
    /// Ensures an unscoped host request has been declared by the plugin.
    pub fn require(&self, permission: Permission) -> Result<(), PermissionDenied> {
        let granted = match permission {
            Permission::SelectedEntryMetadata => self.selected_entry_metadata,
            Permission::SelectedEntryContentRead => self.selected_entry_content_read,
            Permission::SelectedEntryContentWrite => self.selected_entry_content_write,
            Permission::FilesystemRead => !self.filesystem_read.is_empty(),
            Permission::FilesystemWrite => !self.filesystem_write.is_empty(),
            Permission::ClipboardRead => self.clipboard_read,
            Permission::ClipboardWrite => self.clipboard_write,
            Permission::Network => !self.network.is_empty(),
            Permission::ProcessSpawn => self.process_spawn,
            Permission::Notifications => self.notifications,
            Permission::SettingsStorage => self.settings_storage,
        };
        granted.then_some(()).ok_or(PermissionDenied { permission })
    }
}

/// The only declarative contribution families available in API version 1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginContributions {
    /// Action, context-menu, and command-palette contributions.
    pub actions: bool,
    /// Custom data columns.
    pub columns: bool,
    /// Metadata extraction fields.
    pub metadata_extraction: bool,
    /// A directory-entry icon theme, described by a sibling `icon-theme.json`.
    /// Runs no code: no `entrypoint` is required for this contribution alone.
    pub icon_theme: bool,
    /// Templates for "New file from template", read from a sibling `file-templates.json` (task
    /// 0312). Runs no code: no `entrypoint` is required for this contribution alone.
    pub file_templates: bool,
    /// An isolated child-WebView SPA with package-owned assets, independent of the code runtime.
    pub spa_panel: Option<SpaPanelContribution>,
    /// A sandboxed F3 preview renderer for file extensions no built-in renderer claims
    /// (task 0142). Requires the Lua runtime and `selected_entry_content_read`.
    pub preview: Option<PreviewContribution>,
    /// Tools for the chat and terminal agents (task 0387): the entrypoint's `agent_tools()`
    /// lists them and `call_tool(name, args)` runs one. Requires the Lua runtime; a call gets no
    /// host services, so a tool cannot reach more than a plugin without grants can.
    pub agent_tools: bool,
    /// Lifecycle hooks around the agent's turns (task 0394). The entrypoint may define any of
    /// `before_tool(call)`, `after_tool(call, result)`, `on_prompt(text)` and
    /// `on_turn_end(info)`; see the agent hooks documentation for what each may return. Requires
    /// the Lua runtime; a hook gets no host services.
    pub agent_hooks: bool,
}

/// One tool a plugin offers the agent (task 0387), as its `agent_tools()` function returns it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolContribution {
    /// The tool's name within the plugin: letters, digits, `_` and `-`, at most 64.
    pub name: String,
    /// What the model is told it does.
    pub description: String,
    /// JSON Schema of the arguments: an object.
    pub schema: serde_json::Value,
    /// Whether the tool only reads, so it may run alongside other read-only calls.
    #[serde(default)]
    pub read_only: bool,
}

impl AgentToolContribution {
    /// Whether the name, description and schema are usable.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.name.is_empty()
            && self.name.len() <= 64
            && self
                .name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            && !self.description.trim().is_empty()
            && self.schema.is_object()
    }
}

/// How the host renders a plugin preview's `body`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewOutputKind {
    /// Preformatted plain text, rendered as text.
    Text,
    /// HTML the frontend sanitizes (no script, no remote resources) before display.
    Html,
}

/// What a plugin's `preview` function returns for one file (task 0142).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewOutput {
    /// How to interpret [`Self::body`].
    pub kind: PreviewOutputKind,
    /// The rendered preview, bounded by the runtime's output budget.
    pub body: String,
}

/// Which file extensions a plugin's `preview` entrypoint function renders.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewContribution {
    /// Lowercase extensions without dots; must be non-empty and unique.
    pub extensions: Vec<String>,
}

/// Panel entrypoint and optional file-extension activation matches.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpaPanelContribution {
    /// HTML document inside the installed plugin package.
    pub entrypoint: PathBuf,
    /// Plugin-namespaced action id used to open the panel without running plugin code.
    pub action_id: String,
    /// Label for the host action registry, palette, and context menu.
    pub title: String,
    /// Optional shortcut hint (the host decides whether/how to bind it).
    #[serde(default)]
    pub shortcut: Option<String>,
    /// Lowercase extensions without dots; an empty list means explicit activation only.
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// One icon asset referenced by an icon theme (task 0095).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IconDefinition {
    /// SVG asset path, relative to the plugin directory. Must not escape it.
    pub icon_path: PathBuf,
}

/// A distributable directory-entry icon theme, read from `icon-theme.json` when a plugin
/// declares `contributions.icon_theme` (task 0095).
///
/// Modeled on VS Code's file icon theme contribution, trimmed to what the frontend's
/// `EntryIconRegistry` resolves: kind (`file`/`folder`/`symlink`), file extension, and MIME
/// prefix. Pure data plus SVG assets — no code runs for this contribution.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IconThemeManifest {
    /// Every icon asset this theme can reference, keyed by an arbitrary theme-local name.
    pub icon_definitions: BTreeMap<String, IconDefinition>,
    /// Default icon definition key for `file` entries.
    #[serde(default)]
    pub file: Option<String>,
    /// Default icon definition key for `directory` entries.
    #[serde(default)]
    pub folder: Option<String>,
    /// Default icon definition key for `symlink` entries.
    #[serde(default)]
    pub symlink: Option<String>,
    /// Lowercased, dot-less file extension to icon definition key.
    #[serde(default)]
    pub file_extensions: BTreeMap<String, String>,
    /// Exact file name (e.g. `"Cargo.toml"`) to icon definition key, matched before
    /// [`Self::file_extensions`] so `Cargo.lock` can differ from every other `.lock`.
    #[serde(default)]
    pub file_names: BTreeMap<String, String>,
    /// Exact directory name (e.g. `".git"`) to icon definition key, for a collapsed folder
    /// (task 0092 "folder hooks").
    #[serde(default)]
    pub folder_names: BTreeMap<String, String>,
    /// Exact directory name to icon definition key, for that same folder shown expanded.
    #[serde(default)]
    pub folder_names_expanded: BTreeMap<String, String>,
    /// MIME type prefix (e.g. `"image/"`) to icon definition key.
    #[serde(default)]
    pub mime_prefixes: BTreeMap<String, String>,
}

impl IconThemeManifest {
    /// Parses and validates an `icon-theme.json` document.
    pub fn parse(source: &str) -> Result<Self, IconThemeManifestError> {
        let manifest: Self = serde_json::from_str(source).map_err(IconThemeManifestError::Json)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates that every reference resolves to a declared definition and every
    /// `iconPath` is a safe, plugin-directory-relative path (no absolute paths, no `..`).
    pub fn validate(&self) -> Result<(), IconThemeManifestError> {
        if self.icon_definitions.is_empty() {
            return Err(IconThemeManifestError::Empty);
        }
        for (key, definition) in &self.icon_definitions {
            if !Self::is_safe_relative_path(&definition.icon_path) {
                return Err(IconThemeManifestError::UnsafeIconPath(key.clone()));
            }
        }
        for key in [&self.file, &self.folder, &self.symlink]
            .into_iter()
            .flatten()
        {
            self.require_known_key(key)?;
        }
        for key in self
            .file_extensions
            .values()
            .chain(self.file_names.values())
            .chain(self.folder_names.values())
            .chain(self.folder_names_expanded.values())
            .chain(self.mime_prefixes.values())
        {
            self.require_known_key(key)?;
        }
        Ok(())
    }

    fn require_known_key(&self, key: &str) -> Result<(), IconThemeManifestError> {
        if self.icon_definitions.contains_key(key) {
            Ok(())
        } else {
            Err(IconThemeManifestError::UnknownIconDefinition(
                key.to_owned(),
            ))
        }
    }

    fn is_safe_relative_path(path: &Path) -> bool {
        !path.as_os_str().is_empty()
            && !is_absolute_on_any_platform(path)
            && !path
                .components()
                .any(|component| component == Component::ParentDir)
    }
}

/// A manifest is portable data, so "absolute" must not depend on the host's
/// path rules: `Path::is_absolute` accepts `/etc/passwd` as relative on
/// Windows and `C:\secrets` as relative on Unix.
fn is_absolute_on_any_platform(path: &Path) -> bool {
    if path.is_absolute() {
        return true;
    }
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    text.starts_with('/')
        || text.starts_with('\\')
        || matches!(bytes, [drive, b':', ..] if drive.is_ascii_alphabetic())
}

fn is_safe_plugin_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !is_absolute_on_any_platform(path)
        && !path
            .components()
            .any(|component| component == Component::ParentDir)
        && !path.to_string_lossy().contains('\\')
}

/// Icon theme manifest parsing or validation failure.
#[derive(Debug, Error)]
pub enum IconThemeManifestError {
    /// The JSON does not conform to the schema.
    #[error("invalid icon theme manifest: {0}")]
    Json(#[source] serde_json::Error),
    /// The manifest declares no icon assets at all.
    #[error("icon theme manifest declares no icon definitions")]
    Empty,
    /// A `file`/`folder`/`symlink`/extension/MIME mapping references an undeclared key.
    #[error("icon theme manifest references unknown icon definition {0:?}")]
    UnknownIconDefinition(String),
    /// An `iconPath` is absolute or escapes the plugin directory.
    #[error("icon theme manifest icon definition {0:?} has an unsafe iconPath")]
    UnsafeIconPath(String),
}

/// Most templates one plugin may contribute to "New file from template" (task 0312).
pub const MAX_PLUGIN_FILE_TEMPLATES: usize = 30;
/// Longest accepted plugin template body, in characters (task 0312).
pub const MAX_PLUGIN_TEMPLATE_BODY_CHARS: usize = 64 * 1024;
/// The sibling document a plugin with `contributions.file_templates` ships (task 0312).
pub const FILE_TEMPLATES_FILE_NAME: &str = "file-templates.json";

/// One template a plugin contributes to "New file from template" (task 0312). Pure data: the host
/// fills `{date}` and `{name}` on creation, and the plugin never runs code to produce it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FileTemplateContribution {
    /// Identifier unique within the plugin.
    pub id: String,
    /// User-visible name in the template picker.
    pub label: String,
    /// Suggested file name, including its extension; a single path segment.
    pub file_name: String,
    /// Initial file content.
    #[serde(default)]
    pub body: String,
}

/// `file-templates.json` parsing or validation failure.
#[derive(Debug, Error)]
pub enum FileTemplatesError {
    /// The JSON does not conform to the schema.
    #[error("invalid file templates document: {0}")]
    Json(#[source] serde_json::Error),
    /// A template is incomplete, duplicated, or unsafe.
    #[error("invalid file template {0:?}")]
    Invalid(String),
    /// More templates than the host accepts from one plugin.
    #[error("too many file templates: at most {MAX_PLUGIN_FILE_TEMPLATES} are accepted")]
    TooMany,
}

/// Parses and validates a plugin's `file-templates.json`: an array of [`FileTemplateContribution`].
pub fn parse_file_templates(
    source: &str,
) -> Result<Vec<FileTemplateContribution>, FileTemplatesError> {
    let mut templates: Vec<FileTemplateContribution> =
        serde_json::from_str(source).map_err(FileTemplatesError::Json)?;
    if templates.len() > MAX_PLUGIN_FILE_TEMPLATES {
        return Err(FileTemplatesError::TooMany);
    }
    for template in &mut templates {
        template.id = template.id.trim().to_owned();
        template.label = template.label.trim().to_owned();
        template.file_name = template.file_name.trim().to_owned();
    }
    let mut seen: Vec<&str> = Vec::new();
    for template in &templates {
        let id = template.id.trim();
        if id.is_empty()
            || template.label.trim().is_empty()
            || fm_domain::location::validate_name(&template.file_name).is_err()
            || seen.contains(&id)
            || template.body.chars().count() > MAX_PLUGIN_TEMPLATE_BODY_CHARS
        {
            return Err(FileTemplatesError::Invalid(template.id.clone()));
        }
        seen.push(id);
    }
    Ok(templates)
}

/// Plugin action declaration, projected into the host action registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionContribution {
    /// Plugin-namespaced action identifier.
    pub id: String,
    /// User-facing action label.
    pub title: String,
    /// User-facing action description.
    pub description: String,
    /// Whether the host must require exactly one selected entry before this
    /// action is available (task 0055's `sample.copyMarkdownPath` and
    /// similar single-entry actions).
    #[serde(default)]
    pub requires_single_selection: bool,
}

/// One selected entry's name and location, passed into an action invocation
/// (task 0055). Distinct from the host's opaque `EntryId`: the caller already
/// knows the current pane's selection details, so the host does not need its
/// own entry-id resolution registry to invoke a plugin action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedEntryContext {
    /// The entry's display name, e.g. `"report.pdf"`.
    pub name: String,
    /// The entry's location URI, e.g. `"file:///Users/erik/Documents/report.pdf"`.
    pub uri: String,
}

/// Custom column declaration. Values are data, never JavaScript/UI code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnContribution {
    /// Plugin-namespaced column identifier.
    pub id: String,
    /// User-facing column label.
    pub title: String,
}

/// Metadata extraction declaration, namespaced by plugin identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataExtractionContribution {
    /// Plugin-namespaced metadata field.
    pub field: String,
}

/// Narrow services a plugin may request from its host; each method is capability-gated.
pub trait HostServices {
    /// Reads selected-entry metadata only when permitted.
    fn selected_entry_metadata(&self) -> Result<(), PermissionDenied>;
    /// Posts a non-blocking notification only when permitted.
    fn notify(&self, message: &str) -> Result<(), PermissionDenied>;
    /// Writes text to the system clipboard only when permitted.
    fn clipboard_write(&self, text: &str) -> Result<(), PermissionDenied>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_versioned_manifest_with_explicit_permissions() {
        let manifest = PluginManifest::parse(
            r#"id = "example.copy"
name = "Copy"
version = "0.1.0"
api_version = "1"
description = "Copies a selected path"
entrypoint = "plugin.lua"

[permissions]
selected_entry_metadata = true
clipboard_write = true

[contributions]
actions = true
"#,
        )
        .expect("manifest must be valid");

        assert!(manifest.permissions.selected_entry_metadata);
        assert!(manifest.permissions.clipboard_write);
        assert!(manifest.contributions.actions);
        assert!(!manifest.contributions.columns);
    }

    #[test]
    fn existing_lua_and_icon_theme_manifests_default_to_lua_without_a_panel() {
        for source in [
            "id='example.action'\nname='Action'\nversion='1'\napi_version='1'\ndescription='Action'\nentrypoint='plugin.lua'\n[contributions]\nactions=true",
            "id='example.icons'\nname='Icons'\nversion='1'\napi_version='1'\ndescription='Icons'\n[contributions]\nicon_theme=true",
        ] {
            let manifest = PluginManifest::parse(source).expect("legacy manifest");
            assert_eq!(manifest.runtime, PluginRuntimeKind::Lua);
            assert!(manifest.contributions.spa_panel.is_none());
        }
    }

    #[test]
    fn javascript_actions_and_spa_panel_are_orthogonal() {
        let manifest = PluginManifest::parse(
            "id='example.js'\nname='JS'\nversion='1'\napi_version='1'\ndescription='JS action and panel'\nruntime='javascript'\nentrypoint='actions.js'\n[contributions]\nactions=true\n[contributions.spa_panel]\nentrypoint='dist/index.html'\naction_id='example.js.open'\ntitle='Open editor'\nshortcut='Cmd+F4'\nextensions=['svg','png']",
        )
        .expect("JS action and SPA");
        assert_eq!(manifest.runtime, PluginRuntimeKind::Javascript);
        assert!(manifest.contributions.actions);
        let panel = manifest.contributions.spa_panel.expect("panel");
        assert_eq!(panel.entrypoint, PathBuf::from("dist/index.html"));
        assert_eq!(panel.action_id, "example.js.open");
        assert_eq!(panel.title, "Open editor");
        assert_eq!(panel.shortcut.as_deref(), Some("Cmd+F4"));
    }

    #[test]
    fn panel_only_manifest_needs_no_action_entrypoint() {
        let manifest = PluginManifest::parse(
            "id='example.panel'\nname='Panel'\nversion='1'\napi_version='1'\ndescription='Panel'\n[contributions.spa_panel]\nentrypoint='dist/index.html'\naction_id='example.panel.open'\ntitle='Open panel'",
        )
        .expect("panel only");
        assert!(manifest.entrypoint.is_none());
    }

    #[test]
    fn lua_actions_can_contribute_an_independent_panel() {
        let manifest = PluginManifest::parse(
            "id='example.lua'\nname='Lua'\nversion='1'\napi_version='1'\ndescription='Lua action and panel'\nentrypoint='plugin.lua'\n[contributions]\nactions=true\n[contributions.spa_panel]\nentrypoint='panel/index.html'\naction_id='example.lua.open'\ntitle='Open panel'",
        )
        .expect("Lua action and panel");
        assert_eq!(manifest.runtime, PluginRuntimeKind::Lua);
        assert!(manifest.contributions.spa_panel.is_some());
    }

    const PREVIEW_HEAD: &str = "id='example.preview'\nname='Preview'\nversion='1'\napi_version='1'\ndescription='Preview'\nentrypoint='plugin.lua'\n";

    #[test]
    fn parses_a_lua_preview_contribution() {
        let manifest = PluginManifest::parse(&format!(
            "{PREVIEW_HEAD}[permissions]\nselected_entry_content_read=true\n[contributions.preview]\nextensions=['torrent','magnet']"
        ))
        .expect("preview manifest");
        let preview = manifest.contributions.preview.expect("preview");
        assert_eq!(preview.extensions, ["torrent", "magnet"]);
    }

    #[test]
    fn preview_requires_an_entrypoint_and_content_read_grant() {
        let no_entrypoint = "id='example.preview'\nname='Preview'\nversion='1'\napi_version='1'\ndescription='Preview'\n[permissions]\nselected_entry_content_read=true\n[contributions.preview]\nextensions=['torrent']";
        assert!(matches!(
            PluginManifest::parse(no_entrypoint),
            Err(ManifestError::InvalidField("entrypoint"))
        ));
        assert!(matches!(
            PluginManifest::parse(&format!(
                "{PREVIEW_HEAD}[contributions.preview]\nextensions=['torrent']"
            )),
            Err(ManifestError::InvalidField(
                "permissions.selected_entry_content_read"
            ))
        ));
    }

    #[test]
    fn preview_rejects_javascript_and_malformed_extension_lists() {
        let grant = "[permissions]\nselected_entry_content_read=true\n";
        assert!(matches!(
            PluginManifest::parse(&format!(
                "{PREVIEW_HEAD}runtime='javascript'\n{grant}[contributions.preview]\nextensions=['torrent']"
            )),
            Err(ManifestError::InvalidField("contributions.preview"))
        ));
        for extensions in ["[]", "['']", "['TORRENT']", "['a.b']", "['eml','eml']"] {
            assert!(
                matches!(
                    PluginManifest::parse(&format!(
                        "{PREVIEW_HEAD}{grant}[contributions.preview]\nextensions={extensions}"
                    )),
                    Err(ManifestError::InvalidField(
                        "contributions.preview.extensions"
                    ))
                ),
                "{extensions}"
            );
        }
    }

    #[test]
    fn rejects_action_entrypoint_traversal() {
        let error = PluginManifest::parse(
            "id='example.action'\nname='Action'\nversion='1'\napi_version='1'\ndescription='Action'\nentrypoint='../outside.lua'\n[contributions]\nactions=true",
        )
        .expect_err("action may not load outside its package");
        assert!(matches!(error, ManifestError::InvalidField("entrypoint")));
    }

    #[test]
    fn rejects_unsafe_panel_assets_and_extensions() {
        for panel in [
            "entrypoint='../outside.html'\naction_id='example.panel.open'\ntitle='Open panel'",
            "entrypoint='C:\\\\outside.html'\naction_id='example.panel.open'\ntitle='Open panel'",
            "entrypoint='dist/index.js'\naction_id='example.panel.open'\ntitle='Open panel'",
            "entrypoint='dist/index.html'\naction_id='example.panel.open'\ntitle='Open panel'\nextensions=['.svg']",
            "entrypoint='dist/index.html'\naction_id='example.panel.open'\ntitle='Open panel'\nextensions=['SVG']",
            "entrypoint='dist/index.html'\naction_id='example.panel.open'\ntitle='Open panel'\nextensions=['svg','svg']",
            "entrypoint='dist/index.html'\naction_id='other.plugin.open'\ntitle='Open panel'",
            "entrypoint='dist/index.html'\naction_id='example.panel.open'\ntitle=' '",
            "entrypoint='dist/index.html'\naction_id='example.panel.open'\ntitle='Open panel'\nshortcut=' '",
        ] {
            let source = format!(
                "id='example.panel'\nname='Panel'\nversion='1'\napi_version='1'\ndescription='Panel'\n[contributions.spa_panel]\n{panel}"
            );
            assert!(PluginManifest::parse(&source).is_err(), "{panel}");
        }
    }

    #[test]
    fn rejects_unknown_runtime() {
        let error = PluginManifest::parse(
            "id='example.plugin'\nname='Example'\nversion='1'\napi_version='1'\ndescription='Example'\nruntime='node'\nentrypoint='plugin.js'\n[contributions]\nactions=true",
        )
        .expect_err("unknown runtime");
        assert!(matches!(error, ManifestError::Toml(_)));
    }

    #[test]
    fn rejects_unknown_api_versions() {
        let error = PluginManifest::parse(
            "id='example.plugin'\nname='Example'\nversion='1'\napi_version='99'\ndescription='Example'\nentrypoint='plugin.lua'",
        )
        .expect_err("unknown API version must be rejected");

        assert!(matches!(error, ManifestError::UnsupportedApiVersion(version) if version == "99"));
    }

    #[test]
    fn rejects_unknown_permission_keys() {
        let error = PluginManifest::parse(
            "id='example.plugin'\nname='Example'\nversion='1'\napi_version='1'\ndescription='Example'\nentrypoint='plugin.lua'\n[permissions]\nall_files=true",
        )
        .expect_err("unknown capability must be rejected");

        assert!(matches!(error, ManifestError::Toml(_)));
    }

    #[test]
    fn permissions_deny_host_calls_by_default() {
        let error = PluginPermissions::default()
            .require(Permission::ClipboardWrite)
            .expect_err("omitted permission must be denied");

        assert_eq!(error.permission, Permission::ClipboardWrite);
        assert_eq!(
            PluginPermissions::default()
                .require(Permission::SelectedEntryContentWrite)
                .expect_err("selected content write denied by default")
                .permission,
            Permission::SelectedEntryContentWrite
        );
    }

    #[test]
    fn selected_entry_write_is_independent_of_scoped_filesystem_write() {
        let manifest = PluginManifest::parse(
            "id='example.svg'\nname='SVG'\nversion='1'\napi_version='1'\ndescription='Edit selected SVG'\n[permissions]\nselected_entry_content_write=true\n[contributions.spa_panel]\nentrypoint='index.html'\naction_id='example.svg.open'\ntitle='Open SVG'",
        )
        .expect("selected-entry write declaration");
        assert!(
            manifest
                .permissions
                .require(Permission::SelectedEntryContentWrite)
                .is_ok()
        );
        assert_eq!(
            manifest
                .permissions
                .require(Permission::FilesystemWrite)
                .expect_err("selected-entry grant must not allow scoped writes")
                .permission,
            Permission::FilesystemWrite
        );
    }

    #[test]
    fn accepts_an_icon_theme_only_manifest_with_no_entrypoint() {
        let manifest = PluginManifest::parse(
            "id='example.icons'\nname='Icons'\nversion='1'\napi_version='1'\ndescription='An icon theme'\n[contributions]\nicon_theme=true",
        )
        .expect("icon-theme-only manifest needs no entrypoint");

        assert!(manifest.entrypoint.is_none());
        assert!(manifest.contributions.icon_theme);
    }

    #[test]
    fn rejects_an_actions_manifest_with_no_entrypoint() {
        let error = PluginManifest::parse(
            "id='example.plugin'\nname='Example'\nversion='1'\napi_version='1'\ndescription='Example'\n[contributions]\nactions=true",
        )
        .expect_err("actions contribution requires an entrypoint");

        assert!(matches!(error, ManifestError::InvalidField("entrypoint")));
    }

    #[test]
    fn parses_a_valid_icon_theme_manifest() {
        let icon_theme = IconThemeManifest::parse(
            r#"{
                "iconDefinitions": {
                    "folder": {"iconPath": "folder.svg"},
                    "psd": {"iconPath": "icons/psd.svg"}
                },
                "folder": "folder",
                "fileExtensions": {"psd": "psd"},
                "fileNames": {"Cargo.lock": "psd"},
                "mimePrefixes": {"image/": "psd"}
            }"#,
        )
        .expect("valid icon theme manifest");

        assert_eq!(icon_theme.folder.as_deref(), Some("folder"));
        assert_eq!(
            icon_theme.file_extensions.get("psd").map(String::as_str),
            Some("psd")
        );
        assert_eq!(
            icon_theme.file_names.get("Cargo.lock").map(String::as_str),
            Some("psd")
        );
    }

    #[test]
    fn parses_folder_name_hooks_for_collapsed_and_expanded_states() {
        let icon_theme = IconThemeManifest::parse(
            r#"{
                "iconDefinitions": {
                    "folder-cargo": {"iconPath": "folder-cargo.svg"},
                    "folder-cargo-open": {"iconPath": "folder-cargo-open.svg"}
                },
                "folderNames": {".cargo": "folder-cargo"},
                "folderNamesExpanded": {".cargo": "folder-cargo-open"}
            }"#,
        )
        .expect("valid icon theme manifest with folder-name hooks");

        assert_eq!(
            icon_theme.folder_names.get(".cargo").map(String::as_str),
            Some("folder-cargo")
        );
        assert_eq!(
            icon_theme
                .folder_names_expanded
                .get(".cargo")
                .map(String::as_str),
            Some("folder-cargo-open")
        );
    }

    #[test]
    fn rejects_a_folder_name_hook_pointing_at_an_undeclared_definition() {
        let error = IconThemeManifest::parse(
            r#"{
                "iconDefinitions": {"folder": {"iconPath": "folder.svg"}},
                "folderNames": {".cargo": "missing"}
            }"#,
        )
        .expect_err("unknown definition key must be rejected");

        assert!(matches!(
            error,
            IconThemeManifestError::UnknownIconDefinition(key) if key == "missing"
        ));
    }

    #[test]
    fn rejects_a_file_name_pointing_at_an_undeclared_definition() {
        let error = IconThemeManifest::parse(
            r#"{
                "iconDefinitions": {"folder": {"iconPath": "folder.svg"}},
                "fileNames": {"Cargo.lock": "missing"}
            }"#,
        )
        .expect_err("unknown definition key must be rejected");

        assert!(matches!(
            error,
            IconThemeManifestError::UnknownIconDefinition(key) if key == "missing"
        ));
    }

    #[test]
    fn rejects_an_icon_theme_manifest_referencing_an_unknown_definition() {
        let error = IconThemeManifest::parse(
            r#"{"iconDefinitions":{"folder":{"iconPath":"folder.svg"}},"file":"missing"}"#,
        )
        .expect_err("unknown definition reference must be rejected");

        assert!(
            matches!(error, IconThemeManifestError::UnknownIconDefinition(key) if key == "missing")
        );
    }

    #[test]
    fn rejects_an_icon_theme_manifest_with_a_path_traversal_icon_path() {
        let error = IconThemeManifest::parse(
            r#"{"iconDefinitions":{"folder":{"iconPath":"../../etc/passwd"}}}"#,
        )
        .expect_err("path traversal must be rejected");

        assert!(matches!(error, IconThemeManifestError::UnsafeIconPath(key) if key == "folder"));
    }

    #[test]
    fn rejects_an_icon_theme_manifest_with_an_absolute_icon_path() {
        let error = IconThemeManifest::parse(
            r#"{"iconDefinitions":{"folder":{"iconPath":"/etc/passwd"}}}"#,
        )
        .expect_err("absolute path must be rejected");

        assert!(matches!(error, IconThemeManifestError::UnsafeIconPath(key) if key == "folder"));
    }

    #[test]
    fn rejects_an_empty_icon_theme_manifest() {
        let error = IconThemeManifest::parse(r#"{"iconDefinitions":{}}"#)
            .expect_err("empty icon theme must be rejected");

        assert!(matches!(error, IconThemeManifestError::Empty));
    }

    #[test]
    fn action_contribution_defaults_to_no_selection_requirement() {
        let json = r#"{"id":"sample.action","title":"Sample","description":"An action"}"#;
        let contribution: ActionContribution =
            serde_json::from_str(json).expect("must deserialize without the new field");
        assert!(!contribution.requires_single_selection);
    }

    #[test]
    fn selected_entry_context_round_trips_through_serde_json() {
        let entry = SelectedEntryContext {
            name: "report.pdf".to_owned(),
            uri: "file:///Users/erik/Documents/report.pdf".to_owned(),
        };
        let json = serde_json::to_string(&entry).expect("serialization must succeed");
        let parsed: SelectedEntryContext =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(entry, parsed);
    }
}

#[cfg(test)]
mod file_template_tests {
    use super::*;

    #[test]
    fn parses_a_valid_file_templates_document() {
        let templates = parse_file_templates(
            r##"[{"id":"note","label":"Note","fileName":"note.md","body":"# {name}"},
                {"id":"bare","label":"Bare","fileName":"bare.txt"}]"##,
        )
        .expect("valid");
        assert_eq!(templates.len(), 2);
        assert_eq!(templates[0].file_name, "note.md");
        assert_eq!(templates[1].body, "");
    }

    #[test]
    fn trims_contributed_fields_before_they_are_used() {
        let templates =
            parse_file_templates(r#"[{"id":" a ","label":" A ","fileName":" a.txt "}]"#)
                .expect("valid");
        assert_eq!(templates[0].id, "a");
        assert_eq!(templates[0].label, "A");
        assert_eq!(templates[0].file_name, "a.txt");
    }

    #[test]
    fn rejects_unsafe_or_duplicate_templates() {
        for source in [
            r#"[{"id":"a","label":"A","fileName":"../evil.txt"}]"#,
            r#"[{"id":"a","label":"A","fileName":"sub/dir.txt"}]"#,
            r#"[{"id":"a","label":"A","fileName":".."}]"#,
            r#"[{"id":"a","label":"","fileName":"a.txt"}]"#,
            r#"[{"id":"a","label":"A","fileName":"a.txt"},{"id":"a","label":"B","fileName":"b.txt"}]"#,
        ] {
            assert!(
                matches!(
                    parse_file_templates(source),
                    Err(FileTemplatesError::Invalid(_))
                ),
                "accepted {source}"
            );
        }
    }

    #[test]
    fn rejects_unknown_fields_and_too_many_templates() {
        assert!(matches!(
            parse_file_templates(r#"[{"id":"a","label":"A","fileName":"a.txt","enabled":true}]"#),
            Err(FileTemplatesError::Json(_))
        ));
        let many = (0..=MAX_PLUGIN_FILE_TEMPLATES)
            .map(|index| format!(r#"{{"id":"t{index}","label":"T","fileName":"f{index}.txt"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        assert!(matches!(
            parse_file_templates(&format!("[{many}]")),
            Err(FileTemplatesError::TooMany)
        ));
    }
}
