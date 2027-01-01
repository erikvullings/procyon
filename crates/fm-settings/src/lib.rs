//! Settings persistence (task 0030).
//!
//! Settings are versioned and migrated rather than discarded when the schema
//! changes (specification §26), and are written atomically so a crash cannot
//! leave a half-written configuration behind. Reads and writes are serialized
//! across app processes, and older versions cannot quarantine or overwrite a
//! settings document created by a newer version.
//!
//! The same machinery is reusable by other crates through
//! [`VersionedDocument`]: an independently versioned sidecar document stored
//! beside `settings.json` gets strict schema-version reading, migration,
//! validation, and atomic writes without this crate depending on the types it
//! stores.

mod agent_permissions;
mod bundle;
pub mod data_dirs;
mod directory_tree;
mod image_presets;
mod map;
mod mcp;
mod sync_profile;
mod themes;

pub use agent_permissions::{
    AgentPermission, AgentPermissionMode, AgentPermissionRule, AgentPermissionSettings,
    DEFAULT_RULE_SUGGESTION_THRESHOLD, MAX_AGENT_PERMISSION_PATTERN_CHARS,
    MAX_AGENT_PERMISSION_RULES,
};
pub use bundle::{
    Backup, BundleError, ImportMode, Section, SectionPreview, export_settings, import_settings,
    list_backups, preview_import, restore_backup,
};
pub use map::{
    DEFAULT_ATTRIBUTION, DEFAULT_MAX_ZOOM, DEFAULT_TILE_TEMPLATE, MapBasemap, MapGeocoder,
    MapSettings, MapSettingsError, PHOTON_URL,
};
pub use mcp::{
    DEFAULT_MCP_CALL_TIMEOUT_SECS, DEFAULT_MCP_TOOL_SEARCH_THRESHOLD, MAX_MCP_CALL_TIMEOUT_SECS,
    MAX_MCP_NAME_CHARS, MAX_MCP_SERVERS, MAX_MCP_TOOL_SEARCH_THRESHOLD, MIN_MCP_CALL_TIMEOUT_SECS,
    McpSecretSetting, McpServerSettings, McpTransportSettings, is_valid_mcp_name,
};

pub use directory_tree::{DirectoryTreeSettings, MAX_TREE_EXPANDED, MAX_TREE_ROOTS, TreeExpansion};
pub use image_presets::{ImagePreset, MAX_IMAGE_PRESETS};
pub use sync_profile::{
    MAX_SYNC_INTERVAL_MINUTES, MAX_SYNC_PATTERN_CHARS, MAX_SYNC_PATTERNS,
    MAX_SYNC_PROFILE_ID_CHARS, MAX_SYNC_PROFILE_NAME_CHARS, MAX_SYNC_PROFILES,
    MAX_SYNC_RUN_MESSAGE_CHARS, MIN_SYNC_INTERVAL_MINUTES, SyncProfile, SyncProfileCriteria,
    SyncProfileMode, SyncRunOutcome, SyncRunSummary, SyncRunTrigger, SyncSchedule,
    SyncScheduleConfirmation,
};
pub use themes::{CustomTerminalColours, CustomTheme, MAX_CUSTOM_THEMES, ThemeSettings};

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fm_domain::{
    ColumnConfiguration, DirectoryViewMode, FolderThumbnailStyle, IconSize, Location,
    PhotosViewSettings, SavedSearch, SortDescriptor,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Current on-disk settings schema.
pub const CURRENT_SCHEMA_VERSION: u32 = 10;

/// Default largest file, in MiB, read whole to make a thumbnail (task 0500).
pub const DEFAULT_THUMBNAIL_MAX_SOURCE_MIB: u32 = 25;
/// Default number of folder listings a scan of a remote location may spend (task 0516).
pub const DEFAULT_REMOTE_SCAN_LISTING_BUDGET: u32 = 20_000;
/// Default size of the thumbnail cache in MiB (task 0500).
pub const DEFAULT_THUMBNAIL_CACHE_MIB: u32 = 1024;
/// Default semantic indexing source-size limit in MiB.
pub const DEFAULT_SEMANTIC_MAX_SOURCE_MIB: u32 = 64;
const fn default_remote_scan_listing_budget() -> u32 {
    DEFAULT_REMOTE_SCAN_LISTING_BUDGET
}

const fn default_thumbnail_max_source_mib() -> u32 {
    DEFAULT_THUMBNAIL_MAX_SOURCE_MIB
}

const fn default_thumbnail_cache_mib() -> u32 {
    DEFAULT_THUMBNAIL_CACHE_MIB
}
/// First schema version whose installs enable [`DEFAULT_ENABLED_PLUGINS`] automatically.
const DEFAULT_PLUGINS_SCHEMA_VERSION: u64 = 9;
const HUB_WORKTREE_EXCLUSION_SCHEMA_VERSION: u64 = 10;
const HUB_WORKTREE_FOLDER: &str = "copilot-worktrees";
/// Bundled plugins that are on until the user turns them off (task 0142's preview renderers).
/// They only fill extensions no built-in renderer handles and read nothing but the file being
/// previewed, so enabling them by default adds no ambient authority.
pub const DEFAULT_ENABLED_PLUGINS: [&str; 3] = [
    "procyon.preview-eml",
    "procyon.preview-torrent",
    "procyon.preview-vcard-ical",
];
/// Stable settings filename within the platform configuration directory.
pub const SETTINGS_FILE_NAME: &str = "settings.json";
const SETTINGS_LOCK_FILE_NAME: &str = ".settings.lock";

/// UI language (task 0098).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    /// English; also the fallback locale.
    #[default]
    En,
    /// Dutch.
    Nl,
    /// German.
    De,
    /// French.
    Fr,
    /// Spanish.
    Es,
    /// Italian.
    It,
    /// Portuguese.
    Pt,
    /// Polish.
    Pl,
}

/// Application colour theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// Follow the operating-system preference.
    #[default]
    Auto,
    /// Light colours.
    Light,
    /// Dark colours.
    Dark,
    /// Claude Code palette: warm dark terminal with clay accent.
    ClaudeCode,
    /// Solarized light.
    SolarizedLight,
    /// Solarized dark.
    SolarizedDark,
    /// Dracula dark.
    Dracula,
    /// Nord dark.
    Nord,
    /// Gruvbox dark.
    GruvboxDark,
    /// High contrast on white.
    HighContrastLight,
    /// High contrast on black.
    HighContrastDark,
}

/// How file names are ordered (task 0529).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NameSorting {
    /// By the rules of the interface language (`ł` after `l`, numbers in natural order); the default.
    #[default]
    Interface,
    /// By code point, as a plain byte comparison: `B` before `a`, `file10` before `file2`.
    Binary,
    /// By the rules of the language in `Settings::name_sorting_locale` (a BCP 47 tag such as
    /// `sv`), whatever the interface language is.
    Locale,
}

/// Whether folder comparison treats names that differ only in case as one (task 0514).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CompareCase {
    /// Ignore case when a local folder on macOS or Windows is compared; the default.
    #[default]
    Auto,
    /// Always ignore case.
    Ignore,
    /// Never ignore case.
    Match,
}

/// Default tolerance when comparing modification times, in seconds (task 0514).
pub const DEFAULT_COMPARE_TOLERANCE_SECONDS: u32 = 2;

const fn default_compare_tolerance_seconds() -> u32 {
    DEFAULT_COMPARE_TOLERANCE_SECONDS
}

/// Timestamp presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DateFormat {
    /// Compact locale-aware date and time.
    Short,
    /// More descriptive locale-aware date and time.
    Medium,
    /// ISO-8601 representation (`YYYY-MM-DD HH:mm` in local time); the default.
    #[default]
    Iso,
}

/// File-size presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SizeFormat {
    /// Powers of 1024.
    #[default]
    Binary,
    /// Powers of 1000.
    Decimal,
    /// Unscaled byte count.
    Bytes,
}

/// How the quick filter and keyboard type-to-select match entry names (tasks 0310, 0314). Stored
/// globally so a single choice applies to every tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum QuickFilterMatchMode {
    /// Fuzzy subsequence match (0310 default): forgiving, matches abbreviations.
    #[default]
    Fuzzy,
    /// Strict substring match: exact, no surprises when the keyword is known.
    Contains,
}

/// Whether new terminals start their shell with command-block integration (task 0333). `Unset`
/// asks the person once; the choice then applies to every new terminal session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TerminalShellIntegration {
    /// Not decided yet: the terminal asks the person.
    #[default]
    Unset,
    /// Shells start through the Procyon wrappers; the person's own startup files still load.
    Enabled,
    /// Shells start unwrapped; the person declined.
    Disabled,
}

/// Reserved `icon_theme` value selecting the built-in generic glyphs, rather than a distributable
/// icon theme plugin's id (task 0095).
pub const GENERIC_ICON_THEME: &str = "generic";
const LEGACY_CATPPUCCIN_ICON_THEME: &str = "catppuccin";
const CATPPUCCIN_ICON_THEME_PLUGIN: &str = "catppuccin.icons";

/// Default choice for file-operation conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    /// Ask before resolving.
    #[default]
    Ask,
    /// Replace the destination.
    Overwrite,
    /// Keep both entries.
    KeepBoth,
    /// Skip the source entry.
    Skip,
    /// Replace the destination only when it is older than the source (task 0510).
    OverwriteOlder,
    /// Replace the destination only when its size differs from the source (task 0510).
    OverwriteIfSizeDiffers,
}

/// Initial pane arrangement inherited by a newly created workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DefaultPaneLayout {
    /// Two panes arranged horizontally.
    #[default]
    Dual,
    /// One pane.
    Single,
}

/// A named, provider-neutral location saved by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavouriteLocation {
    /// User-visible label, independent of the location's URI.
    pub label: String,
    /// Provider-neutral target, never a host-specific raw path.
    pub location: Location,
}

/// How a multi-rename rule cases the composed filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MultiRenameCaseTransform {
    /// Preserve the composed casing.
    Unchanged,
    /// Convert the whole filename to uppercase.
    Upper,
    /// Convert the whole filename to lowercase.
    Lower,
    /// Title-case the filename stem.
    Title,
}

/// Counter settings used by a multi-rename preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiRenameSequence {
    /// First counter value.
    pub start: i64,
    /// Increment between selected entries.
    pub step: i64,
    /// Minimum number of displayed digits.
    pub padding: u32,
}

/// The complete rule configuration saved in a multi-rename preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiRenameRules {
    /// Search pattern.
    pub search: String,
    /// Replacement text.
    pub replace: String,
    /// Whether `search` is interpreted as a regular expression.
    pub use_regex: bool,
    /// Filename-stem mask.
    pub name_mask: String,
    /// Extension mask.
    pub extension_mask: String,
    /// Counter configuration.
    pub sequence: MultiRenameSequence,
    /// Final casing operation.
    pub case_transform: MultiRenameCaseTransform,
}

/// A user-named reusable multi-rename rule configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiRenamePreset {
    /// Unique user-visible preset name.
    pub name: String,
    /// Rules restored when the preset is loaded.
    pub rules: MultiRenameRules,
}

/// Most saved filter presets kept; later entries are dropped on load and save (task 0169).
pub const MAX_FILTER_PRESETS: usize = 100;
/// Longest preset name, in characters.
pub const MAX_FILTER_PRESET_NAME_CHARS: usize = 80;
/// Longest filter mask text, in characters.
pub const MAX_FILTER_MASK_CHARS: usize = 512;
/// Largest number a filter size or age may carry; keeps values exact in JSON/JavaScript numbers.
pub const MAX_FILTER_NUMBER: u64 = 9_007_199_254_740_991;

/// Which entry kinds a saved pane filter keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FilterKind {
    /// Files, directories and symlinks.
    #[default]
    Any,
    /// Regular files only.
    File,
    /// Directories only.
    Directory,
    /// Symbolic links only.
    Symlink,
}

/// Tri-state constraint used for the hidden and executable criteria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FilterToggle {
    /// No constraint.
    #[default]
    Any,
    /// Only entries that have the property.
    Only,
    /// Only entries that lack the property.
    Exclude,
}

/// Structured criteria of a pane filter. Applied to the loaded directory listing only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterCriteria {
    /// `;`-separated name masks (substring or `*`/`?` glob); blank matches every name.
    pub name: String,
    /// Entry kind constraint.
    pub kind: FilterKind,
    /// Smallest file size in bytes.
    pub min_size: Option<u64>,
    /// Largest file size in bytes.
    pub max_size: Option<u64>,
    /// Keep entries modified within this many days.
    pub modified_within_days: Option<u64>,
    /// Keep entries last modified more than this many days ago.
    pub modified_older_than_days: Option<u64>,
    /// Hidden-state constraint.
    pub hidden: FilterToggle,
    /// Executable-status constraint.
    pub executable: FilterToggle,
}

impl FilterCriteria {
    fn sanitize(&mut self) {
        self.name = self.name.chars().take(MAX_FILTER_MASK_CHARS).collect();
        for value in [
            &mut self.min_size,
            &mut self.max_size,
            &mut self.modified_within_days,
            &mut self.modified_older_than_days,
        ] {
            *value = value.map(|number| number.min(MAX_FILTER_NUMBER));
        }
    }
}

/// A user-named reusable pane filter (task 0169).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterPreset {
    /// Unique user-visible preset name.
    pub name: String,
    /// Criteria restored when the preset is loaded.
    pub criteria: FilterCriteria,
}

/// Scrollback of a new installation, in lines.
pub const DEFAULT_TERMINAL_SCROLLBACK: u32 = 10_000;
/// The accepted scrollback range; every kept line costs memory.
const TERMINAL_SCROLLBACK_RANGE: (u32, u32) = (100, 200_000);

fn sanitize_terminal_scrollback(lines: &mut u32) {
    *lines = (*lines).clamp(TERMINAL_SCROLLBACK_RANGE.0, TERMINAL_SCROLLBACK_RANGE.1);
}

/// Largest file a new installation opens in the in-app editor, in MiB.
pub const DEFAULT_EDITOR_MAX_FILE_MB: u32 = 20;
/// The accepted editor limit; the whole file is held in memory while it is edited.
pub const EDITOR_MAX_FILE_MB_RANGE: (u32, u32) = (1, 64);

/// Largest text file a new installation compares, in MiB.
pub const DEFAULT_DIFF_MAX_FILE_MB: u32 = 200;
/// The accepted comparison limit; large files are indexed, not held in memory.
pub const DIFF_MAX_FILE_MB_RANGE: (u32, u32) = (2, 4096);

fn sanitize_diff_max_file_mb(megabytes: &mut u32) {
    *megabytes = (*megabytes).clamp(DIFF_MAX_FILE_MB_RANGE.0, DIFF_MAX_FILE_MB_RANGE.1);
}

fn sanitize_editor_max_file_mb(megabytes: &mut u32) {
    *megabytes = (*megabytes).clamp(EDITOR_MAX_FILE_MB_RANGE.0, EDITOR_MAX_FILE_MB_RANGE.1);
}

/// Most external terminal applications kept in the "Open Terminal With..." list (task 0127).
pub const MAX_TERMINAL_APPS: usize = 20;
/// Longest accepted terminal application name or launch command.
const MAX_TERMINAL_APP_TEXT_CHARS: usize = 200;

/// An external terminal application offered by "Open Terminal With..." (task 0127).
///
/// `command` is handed to the platform adapter exactly like [`Settings::terminal_command`]
/// (an application name on macOS, an executable on Windows), never interpolated into a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalApp {
    /// Unique user-visible name.
    pub name: String,
    /// Application or executable the platform adapter launches.
    pub command: String,
}

/// The terminals offered until the user edits the list, per platform.
#[must_use]
pub fn default_terminal_apps() -> Vec<TerminalApp> {
    let app = |name: &str, command: &str| TerminalApp {
        name: name.to_owned(),
        command: command.to_owned(),
    };
    if cfg!(target_os = "macos") {
        vec![
            app("Terminal", "Terminal"),
            app("iTerm", "iTerm"),
            app("Ghostty", "Ghostty"),
            app("Warp", "Warp"),
        ]
    } else if cfg!(target_os = "windows") {
        vec![
            app("Windows Terminal", "wt.exe"),
            app("PowerShell", "powershell.exe"),
            app("Command Prompt", "cmd.exe"),
        ]
    } else {
        Vec::new()
    }
}

/// Trims text, drops entries with a blank name or command or a duplicate (case-insensitive)
/// name, and bounds the list.
fn sanitize_terminal_apps(apps: &mut Vec<TerminalApp>) {
    let clean = |text: &str| -> String {
        text.trim()
            .chars()
            .take(MAX_TERMINAL_APP_TEXT_CHARS)
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let mut seen: Vec<String> = Vec::new();
    apps.retain_mut(|app| {
        app.name = clean(&app.name);
        app.command = clean(&app.command);
        let folded = app.name.to_lowercase();
        if app.name.is_empty() || app.command.is_empty() || seen.contains(&folded) {
            return false;
        }
        seen.push(folded);
        true
    });
    apps.truncate(MAX_TERMINAL_APPS);
}

/// Most file templates kept for "New file from template" (task 0312).
pub const MAX_FILE_TEMPLATES: usize = 30;
/// Longest accepted template label or default file name.
const MAX_TEMPLATE_NAME_CHARS: usize = 120;
/// Longest accepted template body, in characters.
pub const MAX_TEMPLATE_BODY_CHARS: usize = 64 * 1024;

/// A file template offered by "New file from template" (task 0312).
///
/// `body` may contain the optional placeholders `{date}` (ISO date) and `{name}` (the new file's
/// name without extension), which the host fills in when the file is created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileTemplate {
    /// Stable identifier; unique within the list.
    pub id: String,
    /// User-visible name in the template picker.
    pub label: String,
    /// Suggested name of the created file, including its extension.
    pub file_name: String,
    /// Initial file content.
    pub body: String,
    /// Disabled templates stay in the list but are not offered.
    pub enabled: bool,
    /// Whether the created file opens in an editor; `false` leaves it closed (task 0312 follow-up).
    #[serde(default = "default_open_in_editor")]
    pub open_in_editor: bool,
}

fn default_open_in_editor() -> bool {
    true
}

/// Bundled default templates, shared with the frontend, which loads the same files so the two
/// lists cannot drift. `index.json` lists them in order; each body is `defaults/<id>.tmpl`.
const DEFAULT_TEMPLATE_INDEX: &str =
    include_str!("../../../frontend/src/features/templates/defaults/index.json");
const DEFAULT_TEMPLATE_BODIES: &[(&str, &str)] = &[
    (
        "text",
        include_str!("../../../frontend/src/features/templates/defaults/text.tmpl"),
    ),
    (
        "markdown",
        include_str!("../../../frontend/src/features/templates/defaults/markdown.tmpl"),
    ),
    (
        "meeting",
        include_str!("../../../frontend/src/features/templates/defaults/meeting.tmpl"),
    ),
    (
        "todo",
        include_str!("../../../frontend/src/features/templates/defaults/todo.tmpl"),
    ),
    (
        "shell",
        include_str!("../../../frontend/src/features/templates/defaults/shell.tmpl"),
    ),
    (
        "python",
        include_str!("../../../frontend/src/features/templates/defaults/python.tmpl"),
    ),
    (
        "typescript",
        include_str!("../../../frontend/src/features/templates/defaults/typescript.tmpl"),
    ),
    (
        "csv",
        include_str!("../../../frontend/src/features/templates/defaults/csv.tmpl"),
    ),
    (
        "gitignore",
        include_str!("../../../frontend/src/features/templates/defaults/gitignore.tmpl"),
    ),
    (
        "html",
        include_str!("../../../frontend/src/features/templates/defaults/html.tmpl"),
    ),
    (
        "json",
        include_str!("../../../frontend/src/features/templates/defaults/json.tmpl"),
    ),
    (
        "blank",
        include_str!("../../../frontend/src/features/templates/defaults/blank.tmpl"),
    ),
    (
        "empty",
        include_str!("../../../frontend/src/features/templates/defaults/empty.tmpl"),
    ),
];

/// One entry of the bundled `index.json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DefaultTemplateEntry {
    id: String,
    label: String,
    file_name: String,
    #[serde(default = "default_open_in_editor")]
    open_in_editor: bool,
}

/// The templates offered until the user edits the list.
#[must_use]
pub fn default_file_templates() -> Vec<FileTemplate> {
    let entries: Vec<DefaultTemplateEntry> =
        serde_json::from_str(DEFAULT_TEMPLATE_INDEX).unwrap_or_default();
    entries
        .into_iter()
        .filter_map(|entry| {
            let (_, body) = DEFAULT_TEMPLATE_BODIES
                .iter()
                .find(|(id, _)| *id == entry.id)?;
            Some(FileTemplate {
                id: entry.id,
                label: entry.label,
                file_name: entry.file_name,
                body: (*body).to_owned(),
                enabled: true,
                open_in_editor: entry.open_in_editor,
            })
        })
        .collect()
}

/// Trims the template folder and drops it when blank.
fn sanitize_template_folder(folder: &mut Option<String>) {
    *folder = folder
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
}

/// Trims labels and names, drops entries with a blank label, an unusable file name or a duplicate
/// id, and bounds the list and each body.
fn sanitize_file_templates(templates: &mut Vec<FileTemplate>) {
    let clean = |text: &str| -> String {
        text.trim()
            .chars()
            .take(MAX_TEMPLATE_NAME_CHARS)
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let mut seen: Vec<String> = Vec::new();
    templates.retain_mut(|template| {
        template.id = clean(&template.id);
        template.label = clean(&template.label);
        template.file_name = clean(&template.file_name);
        if template.body.chars().count() > MAX_TEMPLATE_BODY_CHARS {
            template.body = template
                .body
                .chars()
                .take(MAX_TEMPLATE_BODY_CHARS)
                .collect();
        }
        if template.id.is_empty()
            || template.label.is_empty()
            || fm_domain::location::validate_name(&template.file_name).is_err()
            || seen.contains(&template.id)
        {
            return false;
        }
        seen.push(template.id.clone());
        true
    });
    templates.truncate(MAX_FILE_TEMPLATES);
}

/// Trims names, drops blank or duplicate (case-insensitive) presets, and bounds the list.
fn sanitize_filter_presets(presets: &mut Vec<FilterPreset>) {
    let mut seen: Vec<String> = Vec::new();
    presets.retain_mut(|preset| {
        preset.name = preset
            .name
            .trim()
            .chars()
            .take(MAX_FILTER_PRESET_NAME_CHARS)
            .collect::<String>()
            .trim()
            .to_owned();
        let folded = preset.name.to_lowercase();
        if preset.name.is_empty() || seen.contains(&folded) {
            return false;
        }
        seen.push(folded);
        preset.criteria.sanitize();
        true
    });
    presets.truncate(MAX_FILTER_PRESETS);
}

/// Most folders whose view is remembered; older entries are pruned first (task 0270).
pub const MAX_FOLDER_VIEWS: usize = 500;

/// The view a user chose for one folder, restored when they return to it (task 0270).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderViewMemory {
    /// The folder, keyed by provider and URI (remote folders include their connection).
    pub location: Location,
    /// Sort descriptors, in priority order.
    pub sort: Vec<SortDescriptor>,
    /// Column order and visibility.
    pub columns: Vec<ColumnConfiguration>,
    /// Whether hidden entries are shown.
    pub show_hidden: bool,
    /// Whether directories are grouped before files.
    pub folders_first: bool,
    /// Table or grid.
    pub view_mode: DirectoryViewMode,
    /// Grid tile size.
    pub icon_size: IconSize,
    /// How folders with cover art are drawn (task 0346).
    #[serde(default)]
    pub folder_thumbnails: FolderThumbnailStyle,
    /// Photos view row height and non-picture toggle (task 0450).
    #[serde(default)]
    pub photos: PhotosViewSettings,
}

fn same_folder(left: &Location, right: &Location) -> bool {
    left.provider_id == right.provider_id
        && left.uri.trim_end_matches('/') == right.uri.trim_end_matches('/')
}

/// Most field ids kept per picture-info list; the frontend owns the set of known ids.
const MAX_PICTURE_FIELDS: usize = 32;
/// Longest field id kept in a picture-info list, in bytes.
const MAX_PICTURE_FIELD_ID_LEN: usize = 32;
/// Hover time before a drag opens what is under it, in milliseconds.
const DEFAULT_SPRING_LOAD_DELAY_MS: u32 = 700;
/// Longest spring-loading delay, in milliseconds.
const MAX_SPRING_LOAD_DELAY_MS: u32 = 5_000;
/// Longest hover-tooltip delay, in milliseconds.
const MAX_TOOLTIP_DELAY_MS: u32 = 5_000;

/// Which picture facts grid tiles and hover tooltips show (task 0347). Field ids are opaque here:
/// the frontend's field registry owns them and ignores ids it does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PictureInfoSettings {
    /// Fields shown as extra lines under a grid tile's name; empty shows only the name.
    pub caption_fields: Vec<String>,
    /// Whether hovering a grid tile shows the picture tooltip.
    pub tooltip_enabled: bool,
    /// Hover time before the tooltip appears, in milliseconds.
    pub tooltip_delay_ms: u32,
    /// Fields listed in the tooltip's table.
    pub tooltip_fields: Vec<String>,
}

impl Default for PictureInfoSettings {
    fn default() -> Self {
        let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        Self {
            caption_fields: ids(&["size", "dimensions"]),
            tooltip_enabled: true,
            tooltip_delay_ms: 600,
            tooltip_fields: ids(&[
                "size",
                "dimensions",
                "modified",
                "dateTaken",
                "camera",
                "aperture",
                "shutterSpeed",
                "iso",
                "exposureBias",
                "focalLength",
                "whiteBalance",
                "flash",
                "rating",
                "title",
                "artist",
                "album",
                "genre",
                "year",
                "track",
                "duration",
                "bitrate",
                "sampleRate",
                "audioFormat",
                "frameRate",
                "videoCodec",
            ]),
        }
    }
}

impl PictureInfoSettings {
    /// Drops duplicate and oversized field lists and clamps the delay.
    fn sanitize(&mut self) {
        for fields in [&mut self.caption_fields, &mut self.tooltip_fields] {
            let mut seen = std::collections::BTreeSet::new();
            fields.retain(|id| {
                !id.is_empty() && id.len() <= MAX_PICTURE_FIELD_ID_LEN && seen.insert(id.clone())
            });
            fields.truncate(MAX_PICTURE_FIELDS);
        }
        self.tooltip_delay_ms = self.tooltip_delay_ms.min(MAX_TOOLTIP_DELAY_MS);
    }
}

/// Lightbox preferences, kept for every folder: whether the caption and thumbnails show, the
/// caption size and the slideshow pace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LightboxSettings {
    /// Whether the photo's caption shows under the picture.
    pub captions_visible: bool,
    /// Caption size as a percentage of the default (100 is the default).
    pub caption_scale_percent: u32,
    /// Whether the thumbnail strip shows in the lightbox.
    pub thumbnails_visible: bool,
    /// Slideshow time per photo, in milliseconds.
    pub slideshow_interval_ms: u32,
    /// Whether rating or flagging a photo moves on to the next one (task 0518).
    pub advance_after_rating: bool,
}

/// Smallest caption size, as a percentage of the default.
pub const MIN_CAPTION_SCALE_PERCENT: u32 = 60;
/// Largest caption size, as a percentage of the default.
pub const MAX_CAPTION_SCALE_PERCENT: u32 = 300;
/// Fastest slideshow pace, in milliseconds per photo.
pub const MIN_SLIDESHOW_INTERVAL_MS: u32 = 500;
/// Slowest slideshow pace, in milliseconds per photo.
pub const MAX_SLIDESHOW_INTERVAL_MS: u32 = 60_000;

impl Default for LightboxSettings {
    fn default() -> Self {
        Self {
            captions_visible: true,
            caption_scale_percent: 100,
            thumbnails_visible: false,
            slideshow_interval_ms: 4_500,
            advance_after_rating: false,
        }
    }
}

impl LightboxSettings {
    /// Clamps the caption size and the slideshow pace to their ranges.
    fn sanitize(&mut self) {
        self.caption_scale_percent = self
            .caption_scale_percent
            .clamp(MIN_CAPTION_SCALE_PERCENT, MAX_CAPTION_SCALE_PERCENT);
        self.slideshow_interval_ms = self
            .slideshow_interval_ms
            .clamp(MIN_SLIDESHOW_INTERVAL_MS, MAX_SLIDESHOW_INTERVAL_MS);
    }
}

/// Most extensions kept for the document hub.
const MAX_HUB_EXTENSIONS: usize = 64;
/// Longest extension kept for the document hub, in bytes.
const MAX_HUB_EXTENSION_LEN: usize = 16;
const MAX_HUB_BASE_PATHS: usize = 32;
/// Longest document hub base path, in bytes.
const MAX_HUB_BASE_PATH_LEN: usize = 4_096;
/// Base path meaning "the user's home folder", resolved by the host.
const HUB_HOME_PATH: &str = "~";

/// The "Document hub" virtual folder (task 0357): every file with one of `extensions` below
/// the configured base folders, in one list grouped by extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocumentHubSettings {
    /// Extensions to include, lower case, without the dot.
    pub extensions: Vec<String>,
    /// Folder searched recursively; `~` is the home folder.
    #[serde(
        alias = "basePath",
        deserialize_with = "fm_domain::deserialize_hub_base_paths"
    )]
    pub base_paths: Vec<String>,
    /// Case-insensitive names and glob patterns to skip during the scan.
    pub excluded_file_names: Vec<String>,
    /// Case-insensitive names and glob patterns to skip during the scan.
    pub excluded_directory_names: Vec<String>,
    /// Whether the hub scans hidden files and directories.
    pub show_hidden: bool,
}

fn default_hub_excluded_file_names() -> Vec<String> {
    ["README.md", "LICENSE.txt", "LICENSE.md", "COPYING.txt"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn default_hub_excluded_directory_names() -> Vec<String> {
    [
        "node_modules",
        ".venv",
        ".git",
        ".hg",
        ".svn",
        "__pycache__",
        "Caches",
        "AppData",
        HUB_WORKTREE_FOLDER,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

impl Default for DocumentHubSettings {
    fn default() -> Self {
        Self {
            extensions: [
                "pdf", "docx", "doc", "pptx", "ppt", "xlsx", "xls", "odt", "ods", "odp", "rtf",
                "txt", "md", "epub",
            ]
            .iter()
            .map(|extension| (*extension).to_owned())
            .collect(),
            base_paths: vec![HUB_HOME_PATH.to_owned()],
            excluded_file_names: default_hub_excluded_file_names(),
            excluded_directory_names: default_hub_excluded_directory_names(),
            show_hidden: false,
        }
    }
}

impl DocumentHubSettings {
    /// A plain suffix: letters, digits, `_`, `+` or `-`, so it can never act as a glob or path.
    fn normalise_extension(raw: &str) -> Option<String> {
        let extension = raw.trim().trim_start_matches('.').to_ascii_lowercase();
        let plain = !extension.is_empty()
            && extension.len() <= MAX_HUB_EXTENSION_LEN
            && extension
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-'));
        plain.then_some(extension)
    }

    /// Normalises and deduplicates the extensions, bounds their number, restores the defaults
    /// when none survive, and turns a blank base path into the home folder.
    fn sanitize(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        self.extensions = self
            .extensions
            .iter()
            .filter_map(|raw| Self::normalise_extension(raw))
            .filter(|extension| seen.insert(extension.clone()))
            .take(MAX_HUB_EXTENSIONS)
            .collect();
        if self.extensions.is_empty() {
            self.extensions = Self::default().extensions;
        }
        for names in [
            &mut self.excluded_file_names,
            &mut self.excluded_directory_names,
        ] {
            seen.clear();
            *names = names
                .iter()
                .map(|name| name.trim())
                .filter(|name| {
                    !name.is_empty()
                        && name.len() <= 255
                        && *name != "."
                        && *name != ".."
                        && !name.contains(['/', '\\', '\0'])
                })
                .filter(|name| seen.insert(name.to_lowercase()))
                .take(64)
                .map(str::to_owned)
                .collect();
        }
        seen.clear();
        self.base_paths = self
            .base_paths
            .iter()
            .map(|path| path.trim())
            .filter(|path| {
                !path.is_empty() && path.len() <= MAX_HUB_BASE_PATH_LEN && !path.contains('\0')
            })
            .filter(|path| seen.insert((*path).to_owned()))
            .take(MAX_HUB_BASE_PATHS)
            .map(str::to_owned)
            .collect();
        if self.base_paths.is_empty() {
            self.base_paths.push(HUB_HOME_PATH.to_owned());
        }
    }
}

/// What a photo label of the zero-shot tagger is about (task 0433).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PhotoLabelGroup {
    /// Where or what kind of place: beach, forest, kitchen.
    Scene,
    /// Something in the photo: dog, car, cake.
    Object,
    /// What happened: birthday, wedding, concert.
    Event,
    /// A kind of document: receipt, whiteboard, passport.
    DocumentType,
    /// Memes and picture messages that arrive through messengers.
    Messaging,
    /// Screenshots of a phone or computer screen.
    Screenshot,
}

/// A label the person added to the vocabulary of the photo tagger (task 0433).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoLabelSetting {
    /// The label as it is embedded and stored as a tag (English works best).
    pub text: String,
    /// The group whose threshold applies.
    pub group: PhotoLabelGroup,
}

/// Longest label the person can add, in characters.
pub const MAX_PHOTO_LABEL_CHARS: usize = 64;
/// Most labels the person can add.
pub const MAX_PHOTO_LABELS: usize = 128;
/// Default time window of caption reuse between near-duplicate photos, in minutes.
pub const DEFAULT_CAPTION_REUSE_WINDOW_MINUTES: u32 = 60;
/// Longest caption reuse window the settings keep, in minutes (a week).
pub const MAX_CAPTION_REUSE_WINDOW_MINUTES: u32 = 7 * 24 * 60;

/// Photo tags and caption reuse from the photo embeddings (task 0433).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhotoTagSettings {
    /// Labels the person added to the built-in vocabulary.
    pub labels: Vec<PhotoLabelSetting>,
    /// How close in time two photos must be for one to reuse the other's caption, in minutes;
    /// 0 switches caption reuse off.
    pub caption_reuse_window_minutes: u32,
}

impl Default for PhotoTagSettings {
    fn default() -> Self {
        Self {
            labels: Vec::new(),
            caption_reuse_window_minutes: DEFAULT_CAPTION_REUSE_WINDOW_MINUTES,
        }
    }
}

impl PhotoTagSettings {
    /// Trims labels, drops empty, too long and duplicate ones (case-insensitive), bounds their
    /// number and the reuse window.
    fn sanitize(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        self.labels = self
            .labels
            .iter()
            .filter_map(|label| {
                let text = label.text.split_whitespace().collect::<Vec<_>>().join(" ");
                (!text.is_empty() && text.chars().count() <= MAX_PHOTO_LABEL_CHARS).then_some(
                    PhotoLabelSetting {
                        text,
                        group: label.group,
                    },
                )
            })
            .filter(|label| seen.insert(label.text.to_lowercase()))
            .take(MAX_PHOTO_LABELS)
            .collect();
        self.caption_reuse_window_minutes = self
            .caption_reuse_window_minutes
            .min(MAX_CAPTION_REUSE_WINDOW_MINUTES);
    }
}

/// Where quick capture appends a line (task 0531).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotesCaptureTarget {
    /// The inbox note.
    #[default]
    Inbox,
    /// Today's note.
    Daily,
}

/// Daily note, quick capture and attachment settings (task 0531). Paths are relative to the notes
/// folder, with `/` separators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotesPreferences {
    /// Folder of daily notes; empty for the notes folder itself.
    pub daily_folder: String,
    /// File name of a daily note, without `.md`: `YYYY`, `YY`, `MM` and `DD` are replaced.
    pub daily_format: String,
    /// Note new daily notes start from; empty for a plain title.
    pub daily_template: String,
    /// Folder for pasted images, next to the note.
    pub attachments_folder: String,
    /// Where quick capture appends.
    pub capture_target: NotesCaptureTarget,
    /// The inbox note.
    pub inbox_path: String,
    /// Desktop global shortcut that opens quick capture; empty turns it off.
    pub capture_shortcut: String,
}

impl Default for NotesPreferences {
    fn default() -> Self {
        Self {
            daily_folder: "daily".to_owned(),
            daily_format: "YYYY-MM-DD".to_owned(),
            daily_template: String::new(),
            attachments_folder: "attachments".to_owned(),
            capture_target: NotesCaptureTarget::default(),
            inbox_path: "inbox.md".to_owned(),
            capture_shortcut: String::new(),
        }
    }
}

/// Versioned, application-wide settings. Live workspace content is excluded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// On-disk schema version.
    pub schema_version: u32,
    /// Application theme.
    pub theme: Theme,
    /// UI language.
    pub language: Language,
    /// Base font size in CSS pixels.
    pub font_size: u16,
    /// Directory row height in CSS pixels.
    pub row_height: u16,
    /// Timestamp presentation.
    pub date_format: DateFormat,
    /// How file names are ordered.
    #[serde(default)]
    pub name_sorting: NameSorting,
    /// BCP 47 language tag used when `name_sorting` is `Locale`; empty otherwise.
    #[serde(default)]
    pub name_sorting_locale: String,
    /// Largest file, in MiB, read whole to make a thumbnail; formats with a preview or a partial
    /// read are not limited by it (task 0500).
    #[serde(default = "default_thumbnail_max_source_mib")]
    pub thumbnail_max_source_mib: u32,
    /// Folder listings a disk-usage scan of a remote location may spend before it stops
    /// descending and marks the rest (task 0516).
    #[serde(default = "default_remote_scan_listing_budget")]
    pub remote_scan_listing_budget: u32,
    /// Size of the on-disk thumbnail cache in MiB; the least recently used tiles go first.
    #[serde(default = "default_thumbnail_cache_mib")]
    pub thumbnail_cache_mib: u32,
    /// Whether comparison pairs names that differ only in case (task 0514).
    #[serde(default)]
    pub compare_case: CompareCase,
    /// Modification times closer than this many seconds are equal in a comparison.
    #[serde(default = "default_compare_tolerance_seconds")]
    pub compare_timestamp_tolerance_seconds: u32,
    /// A comparison treats an exact one-hour difference (daylight saving on FAT) as equal.
    #[serde(default)]
    pub compare_ignore_hour_shift: bool,
    /// File-size presentation.
    pub size_format: SizeFormat,
    /// Whether hidden entries are shown by default.
    pub show_hidden_files: bool,
    /// Whether the window toolbar keeps only navigation, search, the workspace switcher and the
    /// command palette, moving every other button into an overflow menu.
    pub compact_toolbar: bool,
    /// Whether an installed `ffmpeg` may convert audio the player cannot play (task 0519).
    pub use_system_ffmpeg: bool,
    /// Whether permanent deletion requires confirmation.
    pub confirm_permanent_delete: bool,
    /// Whether routine copy, move, and Trash operations require confirmation.
    pub confirm_file_operations: bool,
    /// Whether delete, move, rename and copy of a photo take its sidecars (`photo.jpg.xmp`,
    /// `photo.xmp`) along, in the same operation (task 0432).
    pub keep_sidecars_with_photos: bool,
    /// Default operation conflict policy.
    pub default_conflict_policy: ConflictPolicy,
    /// Maximum concurrent operations.
    pub operation_concurrency: u16,
    /// Layout inherited by new workspaces.
    pub default_pane_layout: DefaultPaneLayout,
    /// Columns inherited by new directory tabs.
    pub default_columns: Vec<String>,
    /// Column widths in CSS pixels, keyed by column id. Shared by every tab and pane rather than
    /// persisted per tab, so resizing a column anywhere applies everywhere.
    pub column_widths: BTreeMap<String, u32>,
    /// Action identifier to shortcut mapping.
    pub keybindings: BTreeMap<String, String>,
    /// Enabled plugin identifiers.
    pub enabled_plugins: Vec<String>,
    /// Non-secret plugin configuration. Secrets must use platform secret storage.
    pub plugin_settings: BTreeMap<String, Value>,
    /// Optional terminal executable or command.
    pub terminal_command: Option<String>,
    /// External terminals offered by "Open Terminal With..." (task 0127); independent of
    /// `terminal_command`, which stays the single default for "Open Terminal Here".
    pub terminal_apps: Vec<TerminalApp>,
    /// Templates offered by "New file from template" (task 0312); built-ins until edited.
    pub file_templates: Vec<FileTemplate>,
    /// Host folder whose text files are also offered by "New file from template" (task 0312);
    /// `None` disables the folder source.
    pub template_folder: Option<String>,
    /// Optional text-editor executable or command for `core.edit` (task 0086); `None` falls back
    /// to the platform adapter's default text-editor association.
    pub editor_command: Option<String>,
    /// Locations inherited by newly created panes.
    pub default_start_locations: Vec<String>,
    /// User-managed named locations, in the order shown by the favourites menu.
    pub favourite_locations: Vec<FavouriteLocation>,
    /// Recently visited locations per workspace, newest first.
    pub recent_locations_by_workspace: BTreeMap<String, Vec<Location>>,
    /// User-named reusable multi-rename configurations.
    pub multi_rename_presets: Vec<MultiRenamePreset>,
    /// User-named reusable pane filters (task 0169); sanitized on load and save.
    pub filter_presets: Vec<FilterPreset>,
    /// Saved synchronization profiles (task 0161); sanitized on load and save, never holding
    /// credentials or connection tokens.
    pub sync_profiles: Vec<SyncProfile>,
    /// Durable smart folders. Queries contain provider-neutral locations but
    /// never credentials or connection-session tokens.
    pub saved_searches: Vec<SavedSearch>,
    /// Directory-entry icon set: `"generic"` for the built-in glyphs, or a discovered plugin's id
    /// (task 0095).
    pub icon_theme: String,
    /// Whether the desktop host checks for signed application updates after startup.
    pub check_for_updates_automatically: bool,
    /// Whether update checks also offer beta releases, which reach this channel before they are
    /// approved for the stable one.
    pub check_for_beta_updates: bool,
    /// Whether F3 opens the viewer in its own window instead of a tab in the active pane.
    pub viewer_in_separate_window: bool,
    /// Whether the view (sort, columns, mode) a user picks for a folder is remembered and
    /// restored on their next visit (task 0270). Folders never customised are unaffected.
    pub remember_folder_views: bool,
    /// Remembered folder views, most recently used first, at most [`MAX_FOLDER_VIEWS`]. Owned
    /// by the backend: a client replacing the settings document cannot overwrite it.
    pub folder_views: Vec<FolderViewMemory>,
    /// Basemap of the shared map component (task 0275).
    pub map: MapSettings,
    /// Largest source file, in MiB, that semantic indexing reads; `0` means no limit beyond the
    /// resource profile and the worker's own hard caps.
    pub semantic_max_source_mib: u32,
    /// Indexed roots the corpus-themes view analyses, remembered across sessions (task 0298).
    /// Empty means the whole library. Only one semantic library is active, so this is global.
    pub semantic_theme_root_ids: Vec<String>,
    /// Quick-filter (and type-to-select) match mode; global for every tab (task 0314).
    pub quick_filter_match_mode: QuickFilterMatchMode,
    /// Command-block shell integration for new terminals (task 0333).
    pub terminal_shell_integration: TerminalShellIntegration,
    /// Folder holding the person's Markdown notes (task 0337); `None` until notes are set up.
    /// Owned by the backend: a client replacing the settings document cannot change it.
    pub notes_root: Option<Location>,
    /// Daily note, quick capture and attachments (task 0531). Owned by the backend like
    /// `notes_root`.
    #[serde(default)]
    pub notes_preferences: NotesPreferences,
    /// Whether the terminal assistant (`#` questions, Explain and Fix) is on (task 0336).
    pub terminal_assistant: bool,
    /// Whether the terminal and the active pane keep to the same folder.
    pub terminal_follow_pane: bool,
    /// Lines the embedded terminal keeps above the screen (task 0515).
    pub terminal_scrollback: u32,
    /// Largest file the in-app editor opens, in MiB (task 0512).
    pub editor_max_file_mb: u32,
    /// Largest text file the file comparison reads, in MiB (task 0513).
    pub diff_max_file_mb: u32,
    /// Whether the editor closes brackets and quotes as they are typed.
    pub editor_auto_close_brackets: bool,
    /// Whether the editor marks spaces and tabs.
    pub editor_show_whitespace: bool,
    /// Whether the editor suggests words from the document while typing.
    pub editor_autocomplete: bool,
    /// Whether strictly read-only commands the assistant proposes run without asking.
    pub terminal_auto_run_read_only: bool,
    /// Whether the assistant may create files after approval (task 0338).
    pub terminal_allow_file_writes: bool,
    /// Whether the assistants may read public web pages (`web_fetch`, task 0363). No prompt per
    /// page: each read shows as a step line.
    pub assistant_web_access: bool,
    /// Whether summaries of assistant sessions are kept as notes in `sessions/` of the notes
    /// folder, where `search_notes` finds them (task 0358). Off by default.
    pub assistant_session_memory: bool,
    /// Whether the assistants count how their tool calls go (task 0408): per tool and model
    /// profile, names and counts only, kept for 30 days in app data. On by default, since nothing
    /// leaves the device and no content is recorded.
    pub agent_friction_stats: bool,
    /// Whether the assistants learn lessons from tool calls that failed and were then done right,
    /// and from "Remember this", as notes in `lessons/` of the notes folder, and hand the active
    /// ones back to the model as hints (task 0410). Off by default.
    pub agent_lessons: bool,
    /// Whether lessons learned from recoveries start `active` instead of `proposed` (task 0410).
    /// Off by default; lessons from the person always start active.
    pub agent_lessons_auto_activate: bool,
    /// Whether the function-key bar is hidden while the terminal is open.
    pub terminal_hide_function_keys: bool,
    /// Hover time before a drag opens the folder, tab or breadcrumb under it, in milliseconds;
    /// 0 turns spring-loading off (task 0528).
    pub spring_load_delay_ms: u32,
    /// Whether the function-key bar (F1-F8) is shown at all.
    pub show_function_keys: bool,
    /// Whether the Network section browses the local network (mDNS and WS-Discovery send
    /// multicast, so it is off until the person turns it on, task 0541).
    pub network_discovery_enabled: bool,
    /// Picture captions under grid tiles and hover tooltips (task 0347).
    pub picture_info: PictureInfoSettings,
    /// The lightbox (photo list view): captions, thumbnails and the slideshow pace.
    pub lightbox: LightboxSettings,
    /// The document hub virtual folder (task 0357).
    pub document_hub: DocumentHubSettings,
    /// MCP servers whose tools the agent may use (task 0370).
    pub mcp_servers: Vec<McpServerSettings>,
    /// Source tools above which the assistants search them instead of listing them all; 0 lists
    /// them all (task 0470).
    pub mcp_tool_search_threshold: u32,
    /// What the assistants may do without asking (task 0391).
    pub agent_permissions: AgentPermissionSettings,
    /// Photo tags and caption reuse (task 0433).
    pub photo_tags: PhotoTagSettings,
    /// The person's own colour themes (task 0511).
    pub themes: ThemeSettings,
    /// Saved image batch actions (task 0536).
    #[serde(default)]
    pub image_presets: Vec<ImagePreset>,
    /// The directory-tree sidebar (task 0517).
    #[serde(default)]
    pub directory_tree: DirectoryTreeSettings,
}

impl Settings {
    /// The remembered view for `location`, if any.
    #[must_use]
    pub fn folder_view(&self, location: &Location) -> Option<&FolderViewMemory> {
        self.folder_views
            .iter()
            .find(|memory| same_folder(&memory.location, location))
    }

    /// Records `memory` as the most recently used folder view, pruning the oldest beyond
    /// [`MAX_FOLDER_VIEWS`].
    pub fn remember_folder_view(&mut self, memory: FolderViewMemory) {
        self.folder_views
            .retain(|existing| !same_folder(&existing.location, &memory.location));
        self.folder_views.insert(0, memory);
        self.folder_views.truncate(MAX_FOLDER_VIEWS);
    }

    /// Forgets the remembered view for `location`; returns whether one existed.
    pub fn forget_folder_view(&mut self, location: &Location) -> bool {
        let before = self.folder_views.len();
        self.folder_views
            .retain(|existing| !same_folder(&existing.location, location));
        self.folder_views.len() != before
    }

    /// Drops duplicate folders and anything beyond the bound (a hand-edited or newer file).
    fn normalise_folder_views(&mut self) {
        let mut seen: Vec<Location> = Vec::new();
        self.folder_views.retain(|memory| {
            if seen
                .iter()
                .any(|known| same_folder(known, &memory.location))
            {
                false
            } else {
                seen.push(memory.location.clone());
                true
            }
        });
        self.folder_views.truncate(MAX_FOLDER_VIEWS);
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            theme: Theme::Auto,
            language: Language::En,
            font_size: 13,
            row_height: 20,
            date_format: DateFormat::Iso,
            name_sorting: NameSorting::default(),
            name_sorting_locale: String::new(),
            thumbnail_max_source_mib: DEFAULT_THUMBNAIL_MAX_SOURCE_MIB,
            remote_scan_listing_budget: DEFAULT_REMOTE_SCAN_LISTING_BUDGET,
            thumbnail_cache_mib: DEFAULT_THUMBNAIL_CACHE_MIB,
            compare_case: CompareCase::default(),
            compare_timestamp_tolerance_seconds: DEFAULT_COMPARE_TOLERANCE_SECONDS,
            compare_ignore_hour_shift: false,
            size_format: SizeFormat::Binary,
            show_hidden_files: false,
            compact_toolbar: true,
            use_system_ffmpeg: false,
            confirm_permanent_delete: true,
            confirm_file_operations: true,
            keep_sidecars_with_photos: true,
            default_conflict_policy: ConflictPolicy::Ask,
            operation_concurrency: 2,
            default_pane_layout: DefaultPaneLayout::Dual,
            default_columns: vec![
                "core.name".into(),
                "core.extension".into(),
                "core.size".into(),
                "core.modified".into(),
            ],
            column_widths: BTreeMap::new(),
            keybindings: BTreeMap::new(),
            enabled_plugins: DEFAULT_ENABLED_PLUGINS.map(str::to_owned).to_vec(),
            plugin_settings: BTreeMap::new(),
            terminal_command: None,
            terminal_apps: default_terminal_apps(),
            file_templates: default_file_templates(),
            template_folder: None,
            editor_command: None,
            default_start_locations: Vec::new(),
            favourite_locations: Vec::new(),
            recent_locations_by_workspace: BTreeMap::new(),
            multi_rename_presets: Vec::new(),
            filter_presets: Vec::new(),
            sync_profiles: Vec::new(),
            saved_searches: Vec::new(),
            icon_theme: GENERIC_ICON_THEME.to_owned(),
            check_for_updates_automatically: true,
            check_for_beta_updates: false,
            viewer_in_separate_window: false,
            remember_folder_views: true,
            folder_views: Vec::new(),
            map: MapSettings::default(),
            semantic_max_source_mib: DEFAULT_SEMANTIC_MAX_SOURCE_MIB,
            semantic_theme_root_ids: Vec::new(),
            quick_filter_match_mode: QuickFilterMatchMode::default(),
            terminal_shell_integration: TerminalShellIntegration::default(),
            notes_root: None,
            notes_preferences: NotesPreferences::default(),
            terminal_assistant: true,
            terminal_follow_pane: true,
            terminal_scrollback: DEFAULT_TERMINAL_SCROLLBACK,
            editor_max_file_mb: DEFAULT_EDITOR_MAX_FILE_MB,
            diff_max_file_mb: DEFAULT_DIFF_MAX_FILE_MB,
            editor_auto_close_brackets: true,
            editor_show_whitespace: false,
            editor_autocomplete: true,
            terminal_auto_run_read_only: true,
            terminal_allow_file_writes: true,
            assistant_web_access: true,
            assistant_session_memory: false,
            agent_friction_stats: true,
            agent_lessons: false,
            agent_lessons_auto_activate: false,
            terminal_hide_function_keys: true,
            spring_load_delay_ms: DEFAULT_SPRING_LOAD_DELAY_MS,
            show_function_keys: true,
            network_discovery_enabled: false,
            picture_info: PictureInfoSettings::default(),
            lightbox: LightboxSettings::default(),
            mcp_servers: Vec::new(),
            mcp_tool_search_threshold: DEFAULT_MCP_TOOL_SEARCH_THRESHOLD,
            document_hub: DocumentHubSettings::default(),
            photo_tags: PhotoTagSettings::default(),
            themes: ThemeSettings::default(),
            image_presets: Vec::new(),
            directory_tree: DirectoryTreeSettings::default(),
            agent_permissions: AgentPermissionSettings::default(),
        }
    }
}

/// A recovery warning with a stable code a frontend localises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadWarning {
    /// Stable code, one of the `fm_events::notification_codes` settings codes.
    pub code: &'static str,
    /// English fallback text.
    pub message: String,
    /// Path of the backup holding the unreadable original, when there is one.
    pub backup_path: Option<String>,
}

/// Successful load plus a user-visible recovery warning when defaults were used.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadOutcome {
    /// Loaded or default settings.
    pub settings: Settings,
    /// Recovery warning suitable for a frontend notification.
    pub warning: Option<LoadWarning>,
}

/// Settings storage failure.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// The platform did not expose a user configuration directory.
    #[error("the platform has no user configuration directory")]
    ConfigDirectoryUnavailable,
    /// A filesystem operation failed.
    #[error("settings filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
    /// Settings serialization failed.
    #[error("settings serialization failed: {0}")]
    Serialize(#[from] serde_json::Error),
    /// A newer Procyon version owns this settings document.
    #[error("settings schema version {found} is newer than the supported version {supported}")]
    NewerSchema {
        /// Version found in the settings document.
        found: u64,
        /// Newest version understood by this build.
        supported: u32,
    },
}

/// JSON settings repository rooted in one configuration directory.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    directory: PathBuf,
}

impl SettingsStore {
    /// Creates a store rooted in an explicit directory.
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    /// Creates the production store under the platform-appropriate config directory.
    pub fn platform_default() -> Result<Self, SettingsError> {
        let directory = data_dirs::config_dir()
            .ok_or(SettingsError::ConfigDirectoryUnavailable)?
            .join("procyon");
        Ok(Self::new(directory))
    }

    /// Loads and migrates settings. Malformed files are backed up.
    pub fn load(&self) -> Result<LoadOutcome, SettingsError> {
        let _lock = self.lock_settings()?;
        let path = self.path();
        if !path.exists() {
            return Ok(LoadOutcome {
                settings: Settings::default(),
                warning: None,
            });
        }
        let bytes = fs::read(&path)?;
        reject_newer_settings_schema(&bytes)?;
        match migrate(&bytes) {
            Ok(mut settings) => {
                settings.normalise_folder_views();
                sanitize_filter_presets(&mut settings.filter_presets);
                sanitize_terminal_apps(&mut settings.terminal_apps);
                sanitize_terminal_scrollback(&mut settings.terminal_scrollback);
                sanitize_editor_max_file_mb(&mut settings.editor_max_file_mb);
                sanitize_diff_max_file_mb(&mut settings.diff_max_file_mb);
                sanitize_file_templates(&mut settings.file_templates);
                sanitize_template_folder(&mut settings.template_folder);
                settings.picture_info.sanitize();
                settings.spring_load_delay_ms =
                    settings.spring_load_delay_ms.min(MAX_SPRING_LOAD_DELAY_MS);
                settings.lightbox.sanitize();
                mcp::sanitize_mcp_servers(&mut settings.mcp_servers);
                settings.mcp_tool_search_threshold = settings
                    .mcp_tool_search_threshold
                    .min(MAX_MCP_TOOL_SEARCH_THRESHOLD);
                settings.agent_permissions.sanitize();
                settings.document_hub.sanitize();
                settings.photo_tags.sanitize();
                settings.themes.sanitize();
                image_presets::sanitize_image_presets(&mut settings.image_presets);
                settings.directory_tree.sanitize();
                sync_profile::sanitize_sync_profiles(&mut settings.sync_profiles);
                Ok(LoadOutcome {
                    settings,
                    warning: None,
                })
            }
            Err(_) => {
                fs::create_dir_all(&self.directory)?;
                let backup = self
                    .directory
                    .join(format!("{SETTINGS_FILE_NAME}.corrupt-{}", unix_timestamp()));
                fs::rename(&path, &backup)?;
                Ok(LoadOutcome {
                    settings: Settings::default(),
                    warning: Some(LoadWarning {
                        code: "settingsCorrupt",
                        message: format!(
                            "Settings could not be read. Defaults were loaded and the original was backed up to {}.",
                            backup.display()
                        ),
                        backup_path: Some(backup.display().to_string()),
                    }),
                })
            }
        }
    }

    /// Atomically persists settings using a temporary sibling and rename.
    ///
    /// Only the settings document is rewritten. Independently versioned
    /// sidecar documents in the same directory — such as semantic-library
    /// consent — are never touched, so a stale client cannot revoke or
    /// resurrect consent by replaying an old settings payload.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let _lock = self.lock_settings()?;
        let migrating = match fs::read(self.path()) {
            Ok(bytes) => {
                reject_newer_settings_schema(&bytes)?;
                is_older_schema(&bytes)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        // This write is what makes a migration permanent, so the old file is copied first;
        // otherwise a copy a day is enough. Best effort: saving matters more than the copy.
        let _backup = if migrating {
            bundle::back_up(&self.directory).map(drop)
        } else {
            bundle::back_up_daily(&self.directory)
        };
        let mut current = settings.clone();
        current.schema_version = CURRENT_SCHEMA_VERSION;
        for saved in &mut current.saved_searches {
            for location in &mut saved.query.scope.locations {
                location.uri = sanitize_persisted_location(&location.uri);
            }
        }
        for memory in &mut current.folder_views {
            memory.location.uri = sanitize_persisted_location(&memory.location.uri);
        }
        current.normalise_folder_views();
        sanitize_filter_presets(&mut current.filter_presets);
        sanitize_terminal_apps(&mut current.terminal_apps);
        sanitize_terminal_scrollback(&mut current.terminal_scrollback);
        sanitize_editor_max_file_mb(&mut current.editor_max_file_mb);
        sanitize_diff_max_file_mb(&mut current.diff_max_file_mb);
        sanitize_file_templates(&mut current.file_templates);
        sanitize_template_folder(&mut current.template_folder);
        current.picture_info.sanitize();
        current.spring_load_delay_ms = current.spring_load_delay_ms.min(MAX_SPRING_LOAD_DELAY_MS);
        current.lightbox.sanitize();
        mcp::sanitize_mcp_servers(&mut current.mcp_servers);
        current.mcp_tool_search_threshold = current
            .mcp_tool_search_threshold
            .min(MAX_MCP_TOOL_SEARCH_THRESHOLD);
        current.agent_permissions.sanitize();
        current.document_hub.sanitize();
        current.photo_tags.sanitize();
        current.themes.sanitize();
        image_presets::sanitize_image_presets(&mut current.image_presets);
        current.directory_tree.sanitize();
        sync_profile::sanitize_sync_profiles(&mut current.sync_profiles);
        let bytes = serde_json::to_vec_pretty(&current)?;
        atomic_write(&self.directory, SETTINGS_FILE_NAME, &bytes)?;
        Ok(())
    }

    /// The directory this store keeps its documents in.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Returns the absolute path of an independently versioned sidecar document.
    #[must_use]
    pub fn document_path<D: VersionedDocument>(&self) -> PathBuf {
        self.directory.join(D::FILE_NAME)
    }

    /// Loads a sidecar document through the shared migration machinery.
    ///
    /// Returns `Ok(None)` when the document was never written. Unlike
    /// [`Self::load`], a malformed or unsupported document is a typed failure
    /// rather than a silent reset: sidecar documents may carry durable
    /// consent, which must never be discarded by recovery.
    ///
    /// # Errors
    ///
    /// Returns a typed schema-version, migration, JSON, or filesystem failure.
    pub fn load_document<D: VersionedDocument>(
        &self,
    ) -> Result<Option<D>, DocumentError<D::MigrationError>> {
        let path = self.document_path::<D>();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(DocumentError::Io(error)),
        };
        let value: Value = serde_json::from_slice(&bytes)?;
        let version = schema_version(&value)?;
        if version == 0 || version > D::CURRENT_SCHEMA_VERSION {
            return Err(DocumentError::SchemaVersion(
                SchemaVersionError::Unsupported {
                    found: version,
                    current: D::CURRENT_SCHEMA_VERSION,
                },
            ));
        }
        let migrated = D::migrate(value, version).map_err(DocumentError::Migration)?;
        let document: D = serde_json::from_value(migrated)?;
        document.validate().map_err(DocumentError::Migration)?;
        Ok(Some(document))
    }

    /// Validates and atomically persists a sidecar document.
    ///
    /// # Errors
    ///
    /// Returns a typed validation, JSON, or filesystem failure.
    pub fn save_document<D: VersionedDocument>(
        &self,
        document: &D,
    ) -> Result<(), DocumentError<D::MigrationError>> {
        document.validate().map_err(DocumentError::Migration)?;
        let bytes = serde_json::to_vec_pretty(document)?;
        atomic_write(&self.directory, D::FILE_NAME, &bytes)?;
        Ok(())
    }

    fn path(&self) -> PathBuf {
        self.directory.join(SETTINGS_FILE_NAME)
    }

    fn lock_settings(&self) -> Result<fs::File, SettingsError> {
        fs::create_dir_all(&self.directory)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(SETTINGS_LOCK_FILE_NAME))?;
        fs2::FileExt::lock_exclusive(&lock)?;
        Ok(lock)
    }
}

/// Whether loading these bytes will rewrite them in a newer format.
fn is_older_schema(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).is_ok_and(|value| {
        value
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            < u64::from(CURRENT_SCHEMA_VERSION)
    })
}

fn reject_newer_settings_schema(bytes: &[u8]) -> Result<(), SettingsError> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Ok(());
    };
    let Some(found) = value.get("schemaVersion").and_then(Value::as_u64) else {
        return Ok(());
    };
    if found > u64::from(CURRENT_SCHEMA_VERSION) {
        return Err(SettingsError::NewerSchema {
            found,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    Ok(())
}

fn sanitize_persisted_location(uri: &str) -> String {
    let without_transient = uri.split(['?', '#']).next().unwrap_or(uri);
    let Some((scheme, remainder)) = without_transient.split_once("://") else {
        return without_transient.to_owned();
    };
    let authority_end = remainder.find('/').unwrap_or(remainder.len());
    let (authority, path) = remainder.split_at(authority_end);
    let sanitized_authority = authority.rsplit_once('@').map_or_else(
        || authority.to_owned(),
        |(userinfo, host)| {
            let username = userinfo
                .split_once(':')
                .map_or(userinfo, |(username, _)| username);
            if username.is_empty() {
                host.to_owned()
            } else {
                format!("{username}@{host}")
            }
        },
    );
    format!("{scheme}://{sanitized_authority}{path}")
}

/// Writes `bytes` to `directory/file_name` through a temporary sibling so an
/// interrupted write can never leave a partial document behind.
///
/// # Errors
///
/// Returns the underlying filesystem failure.
pub fn atomic_write(directory: &Path, file_name: &str, bytes: &[u8]) -> Result<(), std::io::Error> {
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        unix_nanos()
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, directory.join(file_name))?;
        sync_directory(directory)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Flushes a directory entry so a rename inside it survives a crash.
///
/// # Errors
///
/// Returns the underlying filesystem failure.
#[cfg(windows)]
pub fn sync_directory(directory: &Path) -> Result<(), std::io::Error> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const ERROR_INVALID_FUNCTION: i32 = 1;
    match OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(directory)?
        .sync_all()
    {
        // Windows exposes directory handles but filesystems do not support
        // flushing them. The file itself was flushed before the atomic rename.
        Err(error) if error.raw_os_error() == Some(ERROR_INVALID_FUNCTION) => Ok(()),
        result => result,
    }
}

/// Flushes a directory entry so a rename inside it survives a crash.
///
/// # Errors
///
/// Returns the underlying filesystem failure.
#[cfg(not(windows))]
pub fn sync_directory(directory: &Path) -> Result<(), std::io::Error> {
    fs::File::open(directory)?.sync_all()
}

/// Reads a document's `schemaVersion` without accepting a substitute.
///
/// Sidecar documents have no legacy unversioned format, so a missing,
/// textual, negative, or fractional version is a hard failure rather than an
/// assumed version one.
///
/// # Errors
///
/// Returns the exact reason the version could not be trusted.
pub fn schema_version(value: &Value) -> Result<u32, SchemaVersionError> {
    let version = value
        .get("schemaVersion")
        .ok_or(SchemaVersionError::Missing)?;
    let number = version.as_u64().ok_or(SchemaVersionError::NotAnInteger)?;
    u32::try_from(number).map_err(|_| SchemaVersionError::NotAnInteger)
}

/// Independently versioned JSON document stored beside `settings.json`.
///
/// Implementors reuse the settings migration machinery — strict version
/// reading, migration, validation, and atomic writes — without their types
/// having to live in this crate, which keeps the dependency direction
/// one-way.
pub trait VersionedDocument: Serialize + DeserializeOwned + Sized {
    /// Typed migration/validation failure owned by the implementing crate.
    type MigrationError: std::error::Error + Send + Sync + 'static;

    /// Stable file name within the configuration directory.
    const FILE_NAME: &'static str;

    /// Schema version written by this build.
    const CURRENT_SCHEMA_VERSION: u32;

    /// Upgrades a strictly versioned JSON document to the current schema.
    ///
    /// `version` is always within `1..=CURRENT_SCHEMA_VERSION`.
    ///
    /// # Errors
    ///
    /// Returns the implementor's typed migration failure.
    fn migrate(value: Value, version: u32) -> Result<Value, Self::MigrationError>;

    /// Rejects a structurally invalid document before it is written or used.
    ///
    /// # Errors
    ///
    /// Returns the implementor's typed validation failure.
    fn validate(&self) -> Result<(), Self::MigrationError>;
}

/// On-disk schema version that cannot be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SchemaVersionError {
    /// The document has no `schemaVersion` member.
    #[error("document has no schemaVersion")]
    Missing,
    /// The version is not a non-negative whole number.
    #[error("document schemaVersion is not a non-negative integer")]
    NotAnInteger,
    /// The version is zero or newer than this build understands.
    #[error("document schemaVersion {found} is unsupported by schema version {current}")]
    Unsupported {
        /// Version found on disk.
        found: u32,
        /// Version written by this build.
        current: u32,
    },
}

/// Sidecar document persistence failure.
#[derive(Debug, Error)]
pub enum DocumentError<E: std::error::Error + Send + Sync + 'static> {
    /// The persisted schema version could not be trusted.
    #[error(transparent)]
    SchemaVersion(#[from] SchemaVersionError),
    /// The document failed its owner's migration or validation.
    #[error(transparent)]
    Migration(E),
    /// A filesystem operation failed.
    #[error("configuration document filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
    /// JSON serialization or deserialization failed.
    #[error("configuration document JSON operation failed: {0}")]
    Json(#[from] serde_json::Error),
}

fn migrate(bytes: &[u8]) -> Result<Settings, serde_json::Error> {
    let mut value: Value = serde_json::from_slice(bytes)?;
    // `settings.json` predates versioning, so an absent version is a documented
    // legacy format and is read as version one. Sidecar documents have no such
    // history and use the strict [`schema_version`] reader instead.
    let version = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    if (1..u64::from(CURRENT_SCHEMA_VERSION)).contains(&version) {
        value["schemaVersion"] = Value::from(CURRENT_SCHEMA_VERSION);
        if version < DEFAULT_PLUGINS_SCHEMA_VERSION {
            for plugin in DEFAULT_ENABLED_PLUGINS {
                enable_plugin(&mut value, plugin);
            }
        }
    } else if version != u64::from(CURRENT_SCHEMA_VERSION) {
        return Err(<serde_json::Error as serde::de::Error>::custom(
            "unsupported settings schema version",
        ));
    }
    if value.get("iconTheme").and_then(Value::as_str) == Some(LEGACY_CATPPUCCIN_ICON_THEME) {
        value["iconTheme"] = Value::from(CATPPUCCIN_ICON_THEME_PLUGIN);
        enable_plugin(&mut value, CATPPUCCIN_ICON_THEME_PLUGIN);
    }
    let mut settings: Settings = serde_json::from_value(value)?;
    if version < HUB_WORKTREE_EXCLUSION_SCHEMA_VERSION {
        let exclusions = &mut settings.document_hub.excluded_directory_names;
        let defaults = default_hub_excluded_directory_names();
        if exclusions
            .iter()
            .eq(defaults.iter().filter(|name| *name != HUB_WORKTREE_FOLDER))
        {
            exclusions.push(HUB_WORKTREE_FOLDER.to_owned());
        }
    }
    Ok(settings)
}

/// Adds `plugin_id` to the document's `enabledPlugins` unless it is already there.
fn enable_plugin(value: &mut Value, plugin_id: &str) {
    if !value.get("enabledPlugins").is_some_and(Value::is_array) {
        value["enabledPlugins"] = Value::Array(Vec::new());
    }
    let enabled = value
        .get_mut("enabledPlugins")
        .and_then(Value::as_array_mut)
        .expect("enabledPlugins was initialized as an array");
    if !enabled
        .iter()
        .any(|plugin| plugin.as_str() == Some(plugin_id))
    {
        enabled.push(Value::from(plugin_id));
    }
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn lightbox_settings_clamp_caption_size_and_slideshow_pace() {
        let mut lightbox = LightboxSettings {
            caption_scale_percent: 10_000,
            slideshow_interval_ms: 1,
            ..LightboxSettings::default()
        };
        lightbox.sanitize();
        assert_eq!(lightbox.caption_scale_percent, MAX_CAPTION_SCALE_PERCENT);
        assert_eq!(lightbox.slideshow_interval_ms, MIN_SLIDESHOW_INTERVAL_MS);
    }

    #[test]
    fn default_settings_show_the_extension_column() {
        assert!(
            Settings::default()
                .default_columns
                .contains(&"core.extension".to_owned())
        );
    }

    #[test]
    fn settings_round_trip_every_application_default() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let settings = Settings {
            theme: Theme::Dark,
            font_size: 15,
            row_height: 31,
            date_format: DateFormat::Iso,
            name_sorting: NameSorting::default(),
            name_sorting_locale: String::new(),
            thumbnail_max_source_mib: DEFAULT_THUMBNAIL_MAX_SOURCE_MIB,
            remote_scan_listing_budget: DEFAULT_REMOTE_SCAN_LISTING_BUDGET,
            thumbnail_cache_mib: DEFAULT_THUMBNAIL_CACHE_MIB,
            compare_case: CompareCase::default(),
            compare_timestamp_tolerance_seconds: DEFAULT_COMPARE_TOLERANCE_SECONDS,
            compare_ignore_hour_shift: false,
            size_format: SizeFormat::Decimal,
            show_hidden_files: true,
            confirm_permanent_delete: false,
            default_conflict_policy: ConflictPolicy::KeepBoth,
            operation_concurrency: 7,
            default_pane_layout: DefaultPaneLayout::Single,
            default_columns: vec!["core.name".into(), "core.size".into()],
            keybindings: [("copy".into(), "Ctrl+C".into())].into(),
            enabled_plugins: vec!["archive".into()],
            plugin_settings: [("archive".into(), serde_json::json!({"level": 3}))].into(),
            terminal_command: Some("alacritty".into()),
            terminal_apps: vec![TerminalApp {
                name: "Alacritty".into(),
                command: "alacritty".into(),
            }],
            file_templates: vec![FileTemplate {
                id: "note".into(),
                label: "Note".into(),
                file_name: "note.md".into(),
                body: "# {name}\n".into(),
                enabled: true,
                open_in_editor: true,
            }],
            editor_command: Some("code --wait".into()),
            default_start_locations: vec!["file:///tmp".into()],
            favourite_locations: vec![FavouriteLocation {
                label: "Temporary files".into(),
                location: Location::new(fm_domain::ProviderId::new("local"), "file:///tmp"),
            }],
            recent_locations_by_workspace: [(
                "workspace-1".into(),
                vec![Location::new(
                    fm_domain::ProviderId::new("local"),
                    "file:///tmp",
                )],
            )]
            .into(),
            multi_rename_presets: vec![MultiRenamePreset {
                name: "Number photos".into(),
                rules: MultiRenameRules {
                    search: "IMG_".into(),
                    replace: String::new(),
                    use_regex: false,
                    name_mask: "holiday-[C]".into(),
                    extension_mask: "[E]".into(),
                    sequence: MultiRenameSequence {
                        start: 10,
                        step: 2,
                        padding: 3,
                    },
                    case_transform: MultiRenameCaseTransform::Lower,
                },
            }],
            filter_presets: vec![FilterPreset {
                name: "Big recent videos".into(),
                criteria: FilterCriteria {
                    name: "*.mkv;*.mp4".into(),
                    kind: FilterKind::File,
                    min_size: Some(1_048_576),
                    modified_within_days: Some(30),
                    hidden: FilterToggle::Exclude,
                    ..FilterCriteria::default()
                },
            }],
            icon_theme: "sample.icons".into(),
            ..Settings::default()
        };

        store.save(&settings).expect("save settings");

        assert_eq!(store.load().expect("load settings").settings, settings);
    }

    #[test]
    fn every_supported_language_round_trips() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());

        for language in [
            Language::En,
            Language::Nl,
            Language::De,
            Language::Fr,
            Language::Es,
            Language::It,
            Language::Pt,
            Language::Pl,
        ] {
            let settings = Settings {
                language,
                ..Settings::default()
            };
            store.save(&settings).expect("save settings");
            assert_eq!(
                store.load().expect("load settings").settings.language,
                language
            );
        }
    }

    #[test]
    fn new_installs_enable_the_default_preview_plugins() {
        assert_eq!(
            Settings::default().enabled_plugins,
            DEFAULT_ENABLED_PLUGINS.map(str::to_owned)
        );
    }

    #[test]
    fn upgrading_from_before_default_plugins_enables_them_once() {
        let settings =
            migrate(br#"{"schemaVersion": 8, "enabledPlugins": ["archive"]}"#).expect("migrate v8");
        assert_eq!(settings.schema_version, CURRENT_SCHEMA_VERSION);
        for plugin in DEFAULT_ENABLED_PLUGINS {
            assert!(
                settings.enabled_plugins.iter().any(|id| id == plugin),
                "{plugin}"
            );
        }
        assert!(settings.enabled_plugins.iter().any(|id| id == "archive"));

        let legacy = migrate(br#"{"enabledPlugins": []}"#).expect("migrate unversioned");
        assert_eq!(legacy.enabled_plugins.len(), DEFAULT_ENABLED_PLUGINS.len());
    }

    #[test]
    fn a_current_schema_user_who_disabled_a_default_plugin_keeps_it_disabled() {
        let settings =
            migrate(br#"{"schemaVersion": 9, "enabledPlugins": ["procyon.preview-eml"]}"#)
                .expect("migrate current");
        assert_eq!(settings.enabled_plugins, ["procyon.preview-eml"]);
    }

    #[test]
    fn named_themes_round_trip_through_their_serialized_names() {
        for (name, theme) in [
            ("claudeCode", Theme::ClaudeCode),
            ("solarizedLight", Theme::SolarizedLight),
            ("solarizedDark", Theme::SolarizedDark),
            ("dracula", Theme::Dracula),
            ("nord", Theme::Nord),
            ("gruvboxDark", Theme::GruvboxDark),
            ("highContrastLight", Theme::HighContrastLight),
            ("highContrastDark", Theme::HighContrastDark),
        ] {
            let parsed: Theme = serde_json::from_str(&format!("\"{name}\"")).expect("theme");
            assert_eq!(parsed, theme);
            assert_eq!(
                serde_json::to_string(&theme).expect("serialize"),
                format!("\"{name}\"")
            );
        }
    }

    #[test]
    fn migrates_the_legacy_catppuccin_theme_to_the_enabled_plugin() {
        let settings = migrate(
            br#"{
                "schemaVersion": 2,
                "iconTheme": "catppuccin",
                "enabledPlugins": []
            }"#,
        )
        .expect("migrate legacy icon theme");

        assert_eq!(settings.icon_theme, CATPPUCCIN_ICON_THEME_PLUGIN);
        assert!(
            settings
                .enabled_plugins
                .contains(&CATPPUCCIN_ICON_THEME_PLUGIN.to_owned())
        );
    }

    #[test]
    fn v1_fixture_migrates_to_the_current_schema_without_losing_values() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            r#"{
              "schemaVersion": 1,
              "theme": "light",
              "fontSize": 16,
              "rowHeight": 30,
              "dateFormat": "iso",
              "sizeFormat": "bytes",
              "showHiddenFiles": true,
              "confirmPermanentDelete": false,
              "defaultConflictPolicy": "overwrite",
              "operationConcurrency": 3
            }"#,
        )
        .expect("write v1 fixture");

        let loaded = SettingsStore::new(directory.path())
            .load()
            .expect("migrate fixture");

        assert_eq!(loaded.settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(loaded.settings.theme, Theme::Light);
        assert_eq!(loaded.settings.font_size, 16);
        assert!(loaded.settings.show_hidden_files);
        assert_eq!(
            loaded.settings.default_columns,
            Settings::default().default_columns
        );
        assert!(loaded.warning.is_none());
    }

    #[test]
    fn v3_fixture_migrates_to_the_current_schema_with_the_default_locale() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            r#"{
              "schemaVersion": 3,
              "theme": "dark"
            }"#,
        )
        .expect("write v3 fixture");

        let loaded = SettingsStore::new(directory.path())
            .load()
            .expect("migrate fixture");

        assert_eq!(loaded.settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(loaded.settings.language, Settings::default().language);
    }

    #[test]
    fn editor_limit_defaults_and_is_kept_in_range() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = SettingsStore::new(directory.path());
        assert_eq!(Settings::default().editor_max_file_mb, 20);
        for (asked, kept) in [(0, 1), (5, 5), (4096, 64)] {
            store
                .save(&Settings {
                    editor_max_file_mb: asked,
                    ..Settings::default()
                })
                .expect("save");
            assert_eq!(
                store.load().expect("load").settings.editor_max_file_mb,
                kept
            );
        }
    }

    #[test]
    fn terminal_scrollback_defaults_and_is_kept_in_range() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let store = SettingsStore::new(temp.path());
        assert_eq!(Settings::default().terminal_scrollback, 10_000);
        for (asked, kept) in [(0, 100), (50_000, 50_000), (u32::MAX, 200_000)] {
            store
                .save(&Settings {
                    terminal_scrollback: asked,
                    ..Settings::default()
                })
                .expect("save");
            assert_eq!(
                store.load().expect("load").settings.terminal_scrollback,
                kept
            );
        }
    }

    #[test]
    fn terminal_apps_default_per_platform_and_survive_a_file_without_them() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            r#"{ "schemaVersion": 9, "theme": "dark" }"#,
        )
        .expect("write fixture without terminalApps");
        let loaded = SettingsStore::new(directory.path()).load().expect("load");
        assert_eq!(loaded.settings.terminal_apps, default_terminal_apps());
    }

    #[test]
    fn terminal_apps_are_sanitized_on_load_and_save() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let app = |name: &str, command: &str| TerminalApp {
            name: name.into(),
            command: command.into(),
        };
        store
            .save(&Settings {
                terminal_apps: vec![
                    app("  Ghostty ", " ghostty "),
                    app("ghostty", "other"),
                    app("", "x"),
                    app("No command", "   "),
                    app("Warp", "Warp"),
                ],
                ..Settings::default()
            })
            .expect("save");
        let loaded = store.load().expect("reload").settings.terminal_apps;
        assert_eq!(loaded, vec![app("Ghostty", "ghostty"), app("Warp", "Warp")]);

        store
            .save(&Settings {
                terminal_apps: (0..MAX_TERMINAL_APPS + 5)
                    .map(|index| app(&format!("t{index}"), "cmd"))
                    .collect(),
                ..Settings::default()
            })
            .expect("save many");
        assert_eq!(
            store.load().expect("reload").settings.terminal_apps.len(),
            MAX_TERMINAL_APPS
        );
    }

    #[test]
    fn file_templates_default_and_survive_a_file_without_them() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            r#"{ "schemaVersion": 9, "theme": "dark" }"#,
        )
        .expect("write fixture without fileTemplates");
        let loaded = SettingsStore::new(directory.path()).load().expect("load");
        assert_eq!(loaded.settings.file_templates, default_file_templates());
    }

    #[test]
    fn template_folder_is_trimmed_and_a_blank_value_turns_it_off() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        store
            .save(&Settings {
                template_folder: Some("  /Users/me/Templates  ".into()),
                ..Settings::default()
            })
            .expect("save");
        let loaded = store.load().expect("reload").settings;
        assert_eq!(
            loaded.template_folder.as_deref(),
            Some("/Users/me/Templates")
        );

        store
            .save(&Settings {
                template_folder: Some("   ".into()),
                ..Settings::default()
            })
            .expect("save");
        assert_eq!(store.load().expect("reload").settings.template_folder, None);
    }

    fn round_trip_document_hub(hub: DocumentHubSettings) -> DocumentHubSettings {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        store
            .save(&Settings {
                document_hub: hub,
                ..Settings::default()
            })
            .expect("save");
        store.load().expect("reload").settings.document_hub
    }

    #[test]
    fn the_document_hub_defaults_to_common_documents_under_the_home_folder() {
        let hub = Settings::default().document_hub;

        assert_eq!(hub.base_paths, ["~"]);
        for extension in ["pdf", "docx", "pptx", "xlsx", "odt", "epub", "md"] {
            assert!(
                hub.extensions
                    .iter()
                    .any(|candidate| candidate == extension),
                "{extension} missing from the default extensions"
            );
        }
    }

    #[test]
    fn document_hub_extensions_are_normalised_and_deduplicated() {
        let hub = round_trip_document_hub(DocumentHubSettings {
            extensions: vec![
                " .PDF ".into(),
                "pdf".into(),
                "Docx".into(),
                "tar.gz".into(),
            ],
            ..DocumentHubSettings::default()
        });

        assert_eq!(hub.extensions, ["pdf", "docx"]);
    }

    #[test]
    fn document_hub_drops_extensions_that_are_not_plain_suffixes() {
        let hub = round_trip_document_hub(DocumentHubSettings {
            extensions: vec![
                "*.pdf".into(),
                "a/b".into(),
                "x,y".into(),
                String::new(),
                "o\u{308}dt".into(),
                "p".repeat(17),
                "odt".into(),
            ],
            ..DocumentHubSettings::default()
        });

        assert_eq!(hub.extensions, ["odt"]);
    }

    #[test]
    fn an_empty_document_hub_extension_list_restores_the_defaults() {
        let hub = round_trip_document_hub(DocumentHubSettings {
            extensions: vec!["  ".into()],
            ..DocumentHubSettings::default()
        });

        assert_eq!(hub.extensions, DocumentHubSettings::default().extensions);
    }

    #[test]
    fn document_hub_keeps_a_bounded_number_of_extensions() {
        let hub = round_trip_document_hub(DocumentHubSettings {
            extensions: (0..200).map(|index| format!("e{index}")).collect(),
            ..DocumentHubSettings::default()
        });

        assert_eq!(hub.extensions.len(), 64);
        assert_eq!(hub.extensions[0], "e0");
    }

    #[test]
    fn the_document_hub_base_paths_are_trimmed_and_deduplicated() {
        let trimmed = round_trip_document_hub(DocumentHubSettings {
            base_paths: vec![
                "  /Users/me/Work  ".into(),
                "/Users/me/Photos".into(),
                "/Users/me/Work".into(),
            ],
            ..DocumentHubSettings::default()
        });
        let blank = round_trip_document_hub(DocumentHubSettings {
            base_paths: vec!["   ".into()],
            ..DocumentHubSettings::default()
        });

        assert_eq!(trimmed.base_paths, ["/Users/me/Work", "/Users/me/Photos"]);
        assert_eq!(blank.base_paths, ["~"]);
    }

    #[test]
    fn document_hub_updates_only_the_old_default_folder_exclusions() {
        let defaults = default_hub_excluded_directory_names();
        let old_defaults: Vec<_> = defaults
            .iter()
            .filter(|name| *name != HUB_WORKTREE_FOLDER)
            .collect();
        for (version, exclusions, expected) in [
            (9, old_defaults.clone(), defaults.iter().collect::<Vec<_>>()),
            (CURRENT_SCHEMA_VERSION, old_defaults.clone(), old_defaults),
            (9, Vec::new(), Vec::new()),
        ] {
            let json = serde_json::json!({
                "schemaVersion": version,
                "documentHub": { "excludedDirectoryNames": exclusions }
            });
            let settings = migrate(&serde_json::to_vec(&json).unwrap()).unwrap();
            assert_eq!(
                settings
                    .document_hub
                    .excluded_directory_names
                    .iter()
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn document_hub_migrates_the_previous_single_base_path() {
        let legacy = serde_json::from_value::<DocumentHubSettings>(serde_json::json!({
            "basePath": "~/Work"
        }))
        .expect("legacy hub settings");
        let hub = round_trip_document_hub(legacy);
        assert_eq!(hub.base_paths, ["~/Work"]);
        let saved = serde_json::to_value(hub).expect("save hub settings");
        assert_eq!(saved["basePaths"], serde_json::json!(["~/Work"]));
        assert!(saved.get("basePath").is_none());
    }

    #[test]
    fn settings_files_from_before_the_document_hub_load_with_its_defaults() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        store.save(&Settings::default()).expect("save");
        let path = directory.path().join("settings.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
        json.as_object_mut().expect("object").remove("documentHub");
        fs::write(&path, serde_json::to_vec(&json).expect("encode")).expect("write");

        let loaded = store.load().expect("reload").settings;

        assert_eq!(loaded.document_hub, DocumentHubSettings::default());
    }

    #[test]
    fn bundled_default_templates_parse_in_full() {
        let index: Vec<DefaultTemplateEntry> =
            serde_json::from_str(DEFAULT_TEMPLATE_INDEX).expect("index.json parses");
        assert_eq!(index.len(), DEFAULT_TEMPLATE_BODIES.len());
        assert_eq!(default_file_templates().len(), index.len());
        assert_eq!(default_file_templates().len(), 13);
        assert!(
            default_file_templates()
                .iter()
                .all(|template| template.enabled)
        );
    }

    #[test]
    fn file_templates_are_sanitized_on_save() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let template = |id: &str, label: &str, file_name: &str| FileTemplate {
            id: id.into(),
            label: label.into(),
            file_name: file_name.into(),
            body: "x".into(),
            enabled: true,
            open_in_editor: true,
        };
        store
            .save(&Settings {
                file_templates: vec![
                    template(" a ", " Alpha ", " a.txt "),
                    template("a", "Duplicate id", "b.txt"),
                    template("b", "", "b.txt"),
                    template("c", "Traversal", "../c.txt"),
                    template("d", "Nested", "sub/d.txt"),
                    template("e", "Dots", ".."),
                    template("f", "Fine", "f.sh"),
                ],
                ..Settings::default()
            })
            .expect("save");
        let loaded = store.load().expect("reload").settings.file_templates;
        assert_eq!(
            loaded,
            vec![
                template("a", "Alpha", "a.txt"),
                template("f", "Fine", "f.sh")
            ]
        );

        let mut oversized = template("big", "Big", "big.txt");
        oversized.body = "y".repeat(MAX_TEMPLATE_BODY_CHARS + 10);
        store
            .save(&Settings {
                file_templates: vec![oversized],
                ..Settings::default()
            })
            .expect("save big");
        assert_eq!(
            store.load().expect("reload").settings.file_templates[0]
                .body
                .len(),
            MAX_TEMPLATE_BODY_CHARS
        );
    }

    #[test]
    fn v4_fixture_migrates_to_empty_multi_rename_presets() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            r#"{
              "schemaVersion": 4,
              "theme": "dark"
            }"#,
        )
        .expect("write v4 fixture");

        let loaded = SettingsStore::new(directory.path())
            .load()
            .expect("migrate fixture");

        assert_eq!(loaded.settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(loaded.settings.multi_rename_presets.is_empty());
        assert!(loaded.warning.is_none());
    }

    #[test]
    fn older_fixtures_load_with_an_empty_filter_preset_list() {
        for version in [1, 4, 8, CURRENT_SCHEMA_VERSION] {
            let settings = migrate(format!(r#"{{"schemaVersion":{version}}}"#).as_bytes())
                .expect("migrate older settings");
            assert!(settings.filter_presets.is_empty(), "v{version}");
        }
    }

    #[test]
    fn filter_presets_are_sanitized_on_load_and_save() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            format!(
                r#"{{"schemaVersion":{CURRENT_SCHEMA_VERSION},"filterPresets":[
                  {{"name":"  Docs ","criteria":{{"name":"*.md","minSize":18446744073709551615}}}},
                  {{"name":"docs","criteria":{{}}}},
                  {{"name":"   ","criteria":{{}}}},
                  {{"name":"Keep","criteria":{{"hidden":"only","kind":"directory"}}}}
                ]}}"#
            ),
        )
        .expect("write fixture");
        let store = SettingsStore::new(directory.path());

        let loaded = store.load().expect("load").settings;

        let names: Vec<_> = loaded
            .filter_presets
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, ["Docs", "Keep"]);
        assert_eq!(
            loaded.filter_presets[0].criteria.min_size,
            Some(MAX_FILTER_NUMBER)
        );
        assert_eq!(loaded.filter_presets[1].criteria.hidden, FilterToggle::Only);

        let oversized = Settings {
            filter_presets: (0..MAX_FILTER_PRESETS + 20)
                .map(|index| FilterPreset {
                    name: format!("p{index}"),
                    criteria: FilterCriteria::default(),
                })
                .collect(),
            ..Settings::default()
        };
        store.save(&oversized).expect("save");
        assert_eq!(
            store.load().expect("reload").settings.filter_presets.len(),
            MAX_FILTER_PRESETS
        );
    }

    fn sample_profile(id: &str, name: &str, left: &str, right: &str) -> SyncProfile {
        SyncProfile {
            id: id.into(),
            name: name.into(),
            left: Location::new(fm_domain::ProviderId::new("local"), left),
            right: Location::new(fm_domain::ProviderId::new("sftp"), right),
            ..SyncProfile::default()
        }
    }

    #[test]
    fn older_fixtures_load_with_an_empty_sync_profile_list() {
        for version in [1, 4, 8, CURRENT_SCHEMA_VERSION] {
            let settings = migrate(format!(r#"{{"schemaVersion":{version}}}"#).as_bytes())
                .expect("migrate older settings");
            assert!(settings.sync_profiles.is_empty(), "v{version}");
        }
    }

    #[test]
    fn sync_profiles_round_trip_and_never_persist_credentials() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let mut leaky = sample_profile(
            "p1",
            "  Photos  ",
            "file:///Users/erik/photos",
            "sftp://erik:hunter2@nas.local/photos?token=abc#frag",
        );
        leaky.include = vec![" *.jpg ".into(), "".into(), "*.jpg".into()];
        leaky.exclude = vec!["cache".into()];
        leaky.schedule = Some(SyncSchedule {
            enabled: true,
            interval_minutes: 1,
            confirmation: SyncScheduleConfirmation::Required,
        });
        leaky.last_run = Some(SyncRunSummary {
            at: "2026-10-24T10:00:00Z".into(),
            trigger: SyncRunTrigger::Scheduled,
            outcome: SyncRunOutcome::Planned,
            planned_items: 3,
            applied_items: 0,
            message: None,
        });
        store
            .save(&Settings {
                sync_profiles: vec![leaky],
                ..Settings::default()
            })
            .expect("save");

        let raw = fs::read_to_string(directory.path().join(SETTINGS_FILE_NAME)).expect("read");
        assert!(!raw.contains("hunter2"), "password leaked: {raw}");
        assert!(!raw.contains("token=abc"), "token leaked: {raw}");

        let loaded = store.load().expect("load").settings;
        let profile = &loaded.sync_profiles[0];
        assert_eq!(profile.name, "Photos");
        assert_eq!(profile.right.uri, "sftp://erik@nas.local/photos");
        assert_eq!(profile.include, ["*.jpg"]);
        assert_eq!(
            profile.schedule.map(|s| s.interval_minutes),
            Some(MIN_SYNC_INTERVAL_MINUTES)
        );
        assert_eq!(profile.last_run.as_ref().map(|r| r.planned_items), Some(3));
    }

    #[test]
    fn sync_profiles_are_sanitized_on_load_and_default_to_safe_schedule_policy() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            format!(
                r#"{{"schemaVersion":{CURRENT_SCHEMA_VERSION},"syncProfiles":[
                  {{"id":"a","name":"Ok","left":{{"provider_id":"local","uri":"file:///a"}},
                    "right":{{"provider_id":"local","uri":"file:///b"}},"schedule":{{"enabled":true}}}},
                  {{"id":"a","name":"Duplicate id","left":{{"provider_id":"local","uri":"file:///a"}},
                    "right":{{"provider_id":"local","uri":"file:///b"}}}},
                  {{"id":"","name":"No id","left":{{"provider_id":"local","uri":"file:///a"}},
                    "right":{{"provider_id":"local","uri":"file:///b"}}}},
                  {{"id":"c","name":"  ","left":{{"provider_id":"local","uri":"file:///a"}},
                    "right":{{"provider_id":"local","uri":"file:///b"}}}},
                  {{"id":"d","name":"No roots","left":{{"provider_id":"local","uri":""}},
                    "right":{{"provider_id":"local","uri":"file:///b"}}}}
                ]}}"#
            ),
        )
        .expect("write fixture");
        let loaded = SettingsStore::new(directory.path())
            .load()
            .expect("load")
            .settings;
        assert_eq!(loaded.sync_profiles.len(), 1);
        let schedule = loaded.sync_profiles[0].schedule.expect("schedule");
        assert_eq!(
            schedule.confirmation,
            SyncScheduleConfirmation::Required,
            "unattended runs must default to human confirmation"
        );
        assert_eq!(loaded.sync_profiles[0].conflict_policy, ConflictPolicy::Ask);
    }

    #[test]
    fn sync_profile_list_is_bounded() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let profiles = (0..MAX_SYNC_PROFILES + 5)
            .map(|index| {
                sample_profile(
                    &format!("p{index}"),
                    &format!("n{index}"),
                    "file:///a",
                    "file:///b",
                )
            })
            .collect();
        store
            .save(&Settings {
                sync_profiles: profiles,
                ..Settings::default()
            })
            .expect("save");
        assert_eq!(
            store.load().expect("load").settings.sync_profiles.len(),
            MAX_SYNC_PROFILES
        );
    }

    #[test]
    fn v5_fixture_migrates_to_empty_saved_searches() {
        let settings =
            migrate(br#"{"schemaVersion":5,"theme":"dark"}"#).expect("migrate v5 settings");

        assert_eq!(settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(settings.saved_searches.is_empty());
    }

    #[test]
    fn v7_fixture_enables_automatic_update_checks_by_default() {
        let settings =
            migrate(br#"{"schemaVersion":7,"theme":"dark"}"#).expect("migrate v7 settings");

        assert_eq!(settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(settings.check_for_updates_automatically);
        assert!(!settings.check_for_beta_updates);
    }

    #[test]
    fn settings_written_before_sidecar_following_keep_sidecars_with_their_photos() {
        let settings = migrate(br#"{"schemaVersion":6,"theme":"dark"}"#).expect("migrate");
        assert!(settings.keep_sidecars_with_photos);
        let off = migrate(br#"{"schemaVersion":6,"keepSidecarsWithPhotos":false}"#)
            .expect("migrate a stored choice");
        assert!(!off.keep_sidecars_with_photos);
    }

    #[test]
    fn photo_tag_settings_default_sanitize_and_survive_older_files() {
        let old = migrate(br#"{"schemaVersion":10}"#).expect("migrate");
        assert!(old.photo_tags.labels.is_empty());
        assert_eq!(
            old.photo_tags.caption_reuse_window_minutes,
            DEFAULT_CAPTION_REUSE_WINDOW_MINUTES
        );
        let mut settings = PhotoTagSettings {
            labels: vec![
                PhotoLabelSetting {
                    text: "  my   cat ".to_owned(),
                    group: PhotoLabelGroup::Object,
                },
                PhotoLabelSetting {
                    text: "MY CAT".to_owned(),
                    group: PhotoLabelGroup::Scene,
                },
                PhotoLabelSetting {
                    text: "   ".to_owned(),
                    group: PhotoLabelGroup::Scene,
                },
                PhotoLabelSetting {
                    text: "x".repeat(MAX_PHOTO_LABEL_CHARS + 1),
                    group: PhotoLabelGroup::Event,
                },
            ],
            caption_reuse_window_minutes: u32::MAX,
        };
        settings.sanitize();
        assert_eq!(settings.labels.len(), 1);
        assert_eq!(settings.labels[0].text, "my cat");
        assert_eq!(
            settings.caption_reuse_window_minutes,
            MAX_CAPTION_REUSE_WINDOW_MINUTES
        );
    }

    #[test]
    fn v6_fixture_enables_routine_operation_confirmation() {
        let settings =
            migrate(br#"{"schemaVersion":6,"theme":"dark"}"#).expect("migrate v6 settings");

        assert_eq!(settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(settings.confirm_file_operations);
    }

    #[test]
    fn saved_search_scope_drops_credentials_and_transient_tokens() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let mut settings = Settings::default();
        settings.saved_searches.push(fm_domain::SavedSearch {
            id: "11111111-1111-4111-8111-111111111111".parse().unwrap(),
            name: "Remote reports".to_owned(),
            pinned: true,
            query: fm_domain::SearchQuery {
                schema_version: fm_domain::SEARCH_QUERY_SCHEMA_VERSION,
                mode: fm_domain::SearchMode::Name,
                scope: fm_domain::SearchScope {
                    excluded_file_names: Vec::new(),
                    excluded_directory_names: Vec::new(),
                    locations: vec![Location::new(
                        fm_domain::ProviderId::new("sftp"),
                        "sftp://alice:secret@example.test/reports?token=temporary#session",
                    )],
                    recurse: true,
                    show_hidden: false,
                    respect_ignore_files: false,
                },
                name: None,
                entry_kinds: vec![fm_domain::SearchEntryKind::File],
                mime_types: Vec::new(),
                min_size_bytes: None,
                max_size_bytes: None,
                modified_after: None,
                modified_before: None,
                content: None,
                semantic: None,
                concept: None,
                git_statuses: Vec::new(),
                tags: Vec::new(),
                metadata: BTreeMap::new(),
            },
        });

        store.save(&settings).expect("save settings");
        let persisted = fs::read_to_string(directory.path().join(SETTINGS_FILE_NAME)).unwrap();
        let loaded = store.load().expect("load settings").settings;

        assert!(!persisted.contains("secret"));
        assert!(!persisted.contains("temporary"));
        assert_eq!(
            loaded.saved_searches[0].query.scope.locations[0].uri,
            "sftp://alice@example.test/reports"
        );
    }

    #[test]
    fn v2_fixture_migrates_to_favourites_and_workspace_recents() {
        let directory = tempdir().expect("temp directory");
        fs::write(
            directory.path().join(SETTINGS_FILE_NAME),
            r#"{
              "schemaVersion": 2,
              "theme": "dark"
            }"#,
        )
        .expect("write v2 fixture");

        let loaded = SettingsStore::new(directory.path())
            .load()
            .expect("migrate fixture");

        assert_eq!(loaded.settings.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(loaded.settings.favourite_locations.is_empty());
        assert!(loaded.settings.recent_locations_by_workspace.is_empty());
    }

    #[test]
    fn corrupt_settings_are_backed_up_and_defaults_are_returned_with_a_warning() {
        let directory = tempdir().expect("temp directory");
        fs::write(directory.path().join(SETTINGS_FILE_NAME), "{not json")
            .expect("write corrupt settings");

        let loaded = SettingsStore::new(directory.path())
            .load()
            .expect("recover corrupt settings");

        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warning.is_some());
        let backups = fs::read_dir(directory.path())
            .expect("read settings directory")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        assert_eq!(backups, 1);
        assert!(!directory.path().join(SETTINGS_FILE_NAME).exists());
    }

    #[test]
    fn settings_from_a_newer_version_are_not_quarantined() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join(SETTINGS_FILE_NAME);
        let newer = format!(
            r#"{{"schemaVersion":{},"dateFormat":"iso","iconTheme":"catppuccin.icons"}}"#,
            CURRENT_SCHEMA_VERSION + 1
        );
        fs::write(&path, &newer).expect("write newer settings");

        let error = SettingsStore::new(directory.path())
            .load()
            .expect_err("older build must reject newer settings");

        assert!(matches!(
            error,
            SettingsError::NewerSchema {
                found,
                supported: CURRENT_SCHEMA_VERSION
            } if found == u64::from(CURRENT_SCHEMA_VERSION + 1)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
        assert_eq!(
            fs::read_dir(directory.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"))
                .count(),
            0
        );
    }

    #[test]
    fn older_version_cannot_overwrite_settings_from_a_newer_version() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join(SETTINGS_FILE_NAME);
        let newer = format!(
            r#"{{"schemaVersion":{},"dateFormat":"iso","iconTheme":"catppuccin.icons"}}"#,
            CURRENT_SCHEMA_VERSION + 1
        );
        fs::write(&path, &newer).expect("write newer settings");

        let error = SettingsStore::new(directory.path())
            .save(&Settings::default())
            .expect_err("older build must not overwrite newer settings");

        assert!(matches!(error, SettingsError::NewerSchema { .. }));
        assert_eq!(fs::read_to_string(path).unwrap(), newer);
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SampleDocument {
        schema_version: u32,
        consented: bool,
    }

    #[derive(Debug, Error, PartialEq, Eq)]
    enum SampleError {
        #[error("sample document schema version {0} is unsupported")]
        UnsupportedSchema(u32),
        #[error("sample document is invalid")]
        Invalid,
    }

    impl VersionedDocument for SampleDocument {
        type MigrationError = SampleError;

        const FILE_NAME: &'static str = "sample-document.json";
        const CURRENT_SCHEMA_VERSION: u32 = 2;

        fn migrate(mut value: Value, version: u32) -> Result<Value, SampleError> {
            match version {
                1 => {
                    value["schemaVersion"] = Value::from(Self::CURRENT_SCHEMA_VERSION);
                    value["consented"] = Value::from(false);
                    Ok(value)
                }
                2 => Ok(value),
                unsupported => Err(SampleError::UnsupportedSchema(unsupported)),
            }
        }

        fn validate(&self) -> Result<(), SampleError> {
            if self.schema_version == Self::CURRENT_SCHEMA_VERSION {
                Ok(())
            } else {
                Err(SampleError::Invalid)
            }
        }
    }

    #[test]
    fn a_sidecar_document_round_trips_and_migrates_through_the_shared_machinery() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let document = SampleDocument {
            schema_version: 2,
            consented: true,
        };

        store.save_document(&document).expect("save document");

        assert_eq!(store.load_document().expect("load"), Some(document));
        assert_eq!(
            store.document_path::<SampleDocument>(),
            directory.path().join("sample-document.json")
        );

        fs::write(
            store.document_path::<SampleDocument>(),
            br#"{"schemaVersion":1}"#,
        )
        .expect("write v1 document");

        assert_eq!(
            store.load_document::<SampleDocument>().expect("migrate"),
            Some(SampleDocument {
                schema_version: 2,
                consented: false,
            })
        );
    }

    #[test]
    fn a_missing_sidecar_document_is_absent_rather_than_defaulted() {
        let directory = tempdir().expect("temp directory");

        assert_eq!(
            SettingsStore::new(directory.path())
                .load_document::<SampleDocument>()
                .expect("absent document"),
            None
        );
    }

    #[test]
    fn a_sidecar_schema_version_is_never_assumed() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let cases: [(&str, SchemaVersionError); 6] = [
            (r#"{"consented":true}"#, SchemaVersionError::Missing),
            (r#"{"schemaVersion":"2"}"#, SchemaVersionError::NotAnInteger),
            (r#"{"schemaVersion":-1}"#, SchemaVersionError::NotAnInteger),
            (r#"{"schemaVersion":1.5}"#, SchemaVersionError::NotAnInteger),
            (
                r#"{"schemaVersion":0}"#,
                SchemaVersionError::Unsupported {
                    found: 0,
                    current: 2,
                },
            ),
            (
                r#"{"schemaVersion":3}"#,
                SchemaVersionError::Unsupported {
                    found: 3,
                    current: 2,
                },
            ),
        ];

        for (json, expected) in cases {
            fs::write(store.document_path::<SampleDocument>(), json).expect("write document");

            match store.load_document::<SampleDocument>() {
                Err(DocumentError::SchemaVersion(actual)) => assert_eq!(actual, expected, "{json}"),
                other => panic!("{json} produced {other:?}"),
            }
        }
    }

    #[test]
    fn saving_settings_never_rewrites_a_sidecar_document() {
        let directory = tempdir().expect("temp directory");
        let store = SettingsStore::new(directory.path());
        let document = SampleDocument {
            schema_version: 2,
            consented: true,
        };
        store.save_document(&document).expect("save document");

        store.save(&Settings::default()).expect("save settings");

        assert_eq!(store.load_document().expect("load"), Some(document));
    }

    fn memory(uri: &str, mode: DirectoryViewMode) -> FolderViewMemory {
        FolderViewMemory {
            location: Location::parse(uri).expect("location"),
            sort: Vec::new(),
            columns: Vec::new(),
            show_hidden: false,
            folders_first: true,
            view_mode: mode,
            icon_size: IconSize::default(),
            folder_thumbnails: FolderThumbnailStyle::default(),
            photos: PhotosViewSettings::default(),
        }
    }

    #[test]
    fn folder_views_are_most_recent_first_unique_and_bounded() {
        let mut settings = Settings::default();
        settings.remember_folder_view(memory("file:///a", DirectoryViewMode::Grid));
        settings.remember_folder_view(memory("file:///b/", DirectoryViewMode::Table));
        settings.remember_folder_view(memory("file:///a/", DirectoryViewMode::Table));
        assert_eq!(settings.folder_views.len(), 2);
        assert_eq!(settings.folder_views[0].location.uri, "file:///a");
        assert_eq!(
            settings
                .folder_view(&Location::parse("file:///b").expect("location"))
                .map(|view| view.view_mode),
            Some(DirectoryViewMode::Table)
        );
        for index in 0..MAX_FOLDER_VIEWS + 20 {
            settings.remember_folder_view(memory(
                &format!("file:///many/{index}"),
                DirectoryViewMode::Grid,
            ));
        }
        assert_eq!(settings.folder_views.len(), MAX_FOLDER_VIEWS);
        // The oldest entries (a, b) were pruned first.
        assert!(
            settings
                .folder_view(&Location::parse("file:///a").expect("location"))
                .is_none()
        );
    }

    #[test]
    fn forgetting_removes_only_that_folder() {
        let mut settings = Settings::default();
        settings.remember_folder_view(memory("file:///a", DirectoryViewMode::Grid));
        settings.remember_folder_view(memory("file:///b", DirectoryViewMode::Grid));
        assert!(settings.forget_folder_view(&Location::parse("file:///a/").expect("location")));
        assert!(!settings.forget_folder_view(&Location::parse("file:///a").expect("location")));
        assert_eq!(settings.folder_views.len(), 1);
    }

    #[test]
    fn remembered_views_persist_and_old_files_default_to_remembering() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = SettingsStore::new(directory.path().to_path_buf());
        let mut settings = Settings::default();
        settings.remember_folder_view(memory("file:///photos", DirectoryViewMode::Grid));
        store.save(&settings).expect("save");
        let loaded = store.load().expect("load").settings;
        assert_eq!(loaded.folder_views, settings.folder_views);
        assert!(loaded.remember_folder_views);

        let legacy = br#"{"schemaVersion":9,"theme":"dark"}"#;
        std::fs::write(directory.path().join("settings.json"), legacy).expect("write legacy");
        let loaded = store.load().expect("load legacy").settings;
        assert!(loaded.remember_folder_views);
        assert!(loaded.folder_views.is_empty());
    }
}
