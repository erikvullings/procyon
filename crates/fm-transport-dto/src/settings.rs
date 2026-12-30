//! Application-wide settings wire contract (specification §26).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{ComparisonCriteriaDto, LocationDto, SearchQueryDto, SyncModeDto};

/// Application colour theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ThemeDto {
    /// Follow the operating system.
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

/// Terminal colours of a custom theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct CustomTerminalColoursDto {
    /// Text colour.
    pub foreground: String,
    /// Background colour.
    pub background: String,
    /// Cursor colour.
    pub cursor: String,
    /// Selection background.
    pub selection: String,
    /// The sixteen ANSI colours in index order.
    pub ansi: Vec<String>,
}

/// A theme copied from a built-in one or imported from another program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CustomThemeDto {
    /// Stable identifier.
    pub id: String,
    /// Name shown in the picker.
    pub name: String,
    /// The built-in theme that supplies every colour not overridden here.
    pub based_on: ThemeDto,
    /// Interface colours by token name.
    #[serde(default)]
    pub colours: BTreeMap<String, String>,
    /// Syntax colours by token name.
    #[serde(default)]
    pub syntax: BTreeMap<String, String>,
    /// Terminal colours.
    #[serde(default)]
    pub terminal: CustomTerminalColoursDto,
}

/// Custom themes and which of them is in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSettingsDto {
    /// The person's own themes.
    #[serde(default)]
    pub custom: Vec<CustomThemeDto>,
    /// The custom theme shown instead of the built-in choice, if any.
    #[serde(default)]
    pub active_custom_id: Option<String>,
}

/// UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LanguageDto {
    /// English; also the fallback locale.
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

/// How file names are ordered (task 0529).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum NameSortingDto {
    /// By the interface language's rules.
    #[default]
    Interface,
    /// By code point.
    Binary,
    /// By the language named in `nameSortingLocale`.
    Locale,
}

/// Whether folder comparison treats names that differ only in case as one (task 0514).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum CompareCaseDto {
    /// Ignore case for a local folder on macOS or Windows.
    #[default]
    Auto,
    /// Always ignore case.
    Ignore,
    /// Never ignore case.
    Match,
}

const fn default_compare_tolerance_seconds() -> u32 {
    2
}

/// Timestamp presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DateFormatDto {
    /// Compact locale-aware format.
    Short,
    /// Descriptive locale-aware format.
    Medium,
    /// ISO-8601.
    Iso,
}

/// File-size presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SizeFormatDto {
    /// Powers of 1024.
    Binary,
    /// Powers of 1000.
    Decimal,
    /// Raw bytes.
    Bytes,
}

/// Default operation conflict choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicyDto {
    /// Ask the user.
    Ask,
    /// Replace the destination.
    Overwrite,
    /// Keep both entries.
    KeepBoth,
    /// Skip the source.
    Skip,
    /// Replace the destination only when it is older than the source.
    OverwriteOlder,
    /// Replace the destination only when its size differs from the source.
    OverwriteIfSizeDiffers,
}

/// Layout inherited by a new workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DefaultPaneLayoutDto {
    /// Two panes.
    Dual,
    /// One pane.
    Single,
}

/// Quick-filter (and type-to-select) matching strategy, global for every tab (task 0314).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum QuickFilterMatchModeDto {
    /// Fuzzy subsequence match (0310 default): forgiving, matches abbreviations.
    Fuzzy,
    /// Strict substring match: exact, no surprises when the keyword is known.
    Contains,
}

fn quick_filter_match_mode_default() -> QuickFilterMatchModeDto {
    QuickFilterMatchModeDto::Fuzzy
}

/// Command-block shell integration for new terminals (task 0333).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TerminalShellIntegrationDto {
    /// Not decided yet: the terminal asks the person.
    Unset,
    /// Shells start through the Procyon wrappers.
    Enabled,
    /// Shells start unwrapped.
    Disabled,
}

const fn terminal_assistant_default() -> bool {
    true
}

const fn terminal_follow_pane_default() -> bool {
    true
}

const fn terminal_scrollback_default() -> u32 {
    10_000
}

const fn editor_max_file_mb_default() -> u32 {
    20
}

const fn diff_max_file_mb_default() -> u32 {
    200
}

const fn editor_preference_default() -> bool {
    true
}

const fn terminal_auto_run_read_only_default() -> bool {
    true
}

const fn terminal_allow_file_writes_default() -> bool {
    true
}

const fn agent_friction_stats_default() -> bool {
    true
}

const fn assistant_web_access_default() -> bool {
    true
}

const fn mcp_tool_search_threshold_default() -> u32 {
    40
}

const fn spring_load_delay_ms_default() -> u32 {
    700
}

const fn terminal_hide_function_keys_default() -> bool {
    true
}

const fn show_function_keys_default() -> bool {
    true
}

fn terminal_shell_integration_default() -> TerminalShellIntegrationDto {
    TerminalShellIntegrationDto::Unset
}

/// A named, provider-neutral location saved by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FavouriteLocationDto {
    /// User-visible label, independent of the location URI.
    pub label: String,
    /// Provider-neutral location target.
    pub location: LocationDto,
}

/// An external terminal application offered by "Open Terminal With...".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAppDto {
    /// Unique user-visible name.
    pub name: String,
    /// Application or executable the host launches; never run through a shell.
    pub command: String,
}

/// A file template offered by "New file from template".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTemplateDto {
    /// Stable identifier; unique within the list.
    pub id: String,
    /// User-visible name in the template picker.
    pub label: String,
    /// Suggested name of the created file, including its extension.
    pub file_name: String,
    /// Initial file content; `{date}` and `{name}` are filled in on creation.
    pub body: String,
    /// Disabled templates are kept but not offered.
    pub enabled: bool,
    /// Whether the created file opens in an editor; `false` leaves it closed.
    #[serde(default = "open_in_editor_default")]
    pub open_in_editor: bool,
}

fn open_in_editor_default() -> bool {
    true
}

/// How a multi-rename rule cases the composed filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MultiRenameCaseTransformDto {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MultiRenameSequenceDto {
    /// First counter value.
    pub start: i64,
    /// Increment between selected entries.
    pub step: i64,
    /// Minimum number of displayed digits.
    pub padding: u32,
}

/// Complete multi-rename rule configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MultiRenameRulesDto {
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
    pub sequence: MultiRenameSequenceDto,
    /// Final casing operation.
    pub case_transform: MultiRenameCaseTransformDto,
}

/// A user-named reusable multi-rename rule configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MultiRenamePresetDto {
    /// Unique user-visible preset name.
    pub name: String,
    /// Rules restored when the preset is loaded.
    pub rules: MultiRenameRulesDto,
}

/// Entry-kind constraint of a saved pane filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FilterKindDto {
    /// Files, directories and symlinks.
    Any,
    /// Regular files only.
    File,
    /// Directories only.
    Directory,
    /// Symbolic links only.
    Symlink,
}

/// Tri-state constraint of a saved pane filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FilterToggleDto {
    /// No constraint.
    Any,
    /// Only entries that have the property.
    Only,
    /// Only entries that lack the property.
    Exclude,
}

/// Structured pane-filter criteria applied to the loaded directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilterCriteriaDto {
    /// `;`-separated name masks (substring or `*`/`?` glob).
    pub name: String,
    /// Entry kind constraint.
    pub kind: FilterKindDto,
    /// Smallest size in bytes.
    pub min_size: Option<u64>,
    /// Largest size in bytes.
    pub max_size: Option<u64>,
    /// Keep entries modified within this many days.
    pub modified_within_days: Option<u64>,
    /// Keep entries last modified more than this many days ago.
    pub modified_older_than_days: Option<u64>,
    /// Hidden-state constraint.
    pub hidden: FilterToggleDto,
    /// Executable-status constraint.
    pub executable: FilterToggleDto,
}

/// A user-named reusable pane filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilterPresetDto {
    /// Unique user-visible preset name.
    pub name: String,
    /// Criteria restored when the preset is loaded.
    pub criteria: FilterCriteriaDto,
}

/// Whether a scheduled synchronization run needs a human before anything changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SyncScheduleConfirmationDto {
    /// A person reviews and applies every scheduled plan.
    Required,
    /// Only additions to a side that lacks the entry are applied unattended.
    AutoApplyAdditions,
}

/// Opt-in schedule of a synchronization profile; fires only while the app is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncScheduleDto {
    /// Explicit opt-in.
    pub enabled: bool,
    /// Minutes between plan preparations (5 to 10080).
    pub interval_minutes: u32,
    /// Human-confirmation policy.
    pub confirmation: SyncScheduleConfirmationDto,
}

/// What started a synchronization run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SyncRunTriggerDto {
    /// The user ran the profile.
    Manual,
    /// The schedule fired.
    Scheduled,
}

/// How a synchronization run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SyncRunOutcomeDto {
    /// A plan was prepared and awaits review.
    Planned,
    /// The plan was applied.
    Applied,
    /// Nothing differed.
    UpToDate,
    /// The plan was dismissed without applying.
    Dismissed,
    /// The run failed.
    Failed,
}

/// Summary of a profile's most recent run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncRunSummaryDto {
    /// RFC 3339 timestamp.
    pub at: String,
    /// What started the run.
    pub trigger: SyncRunTriggerDto,
    /// How it ended.
    pub outcome: SyncRunOutcomeDto,
    /// Rows in the plan.
    pub planned_items: u32,
    /// Rows applied.
    pub applied_items: u32,
    /// Actionable failure text.
    pub message: Option<String>,
}

/// A named, saved synchronization pair. Never carries credentials or connection tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncProfileDto {
    /// Stable identifier.
    pub id: String,
    /// User-visible name.
    pub name: String,
    /// Root compared as "left".
    pub left: LocationDto,
    /// Root compared as "right".
    pub right: LocationDto,
    /// Direction.
    pub mode: SyncModeDto,
    /// Comparison mode.
    pub criteria: ComparisonCriteriaDto,
    /// Include hidden entries.
    pub show_hidden: bool,
    /// Glob patterns a path must match; empty admits all.
    pub include: Vec<String>,
    /// Glob patterns that are never planned.
    pub exclude: Vec<String>,
    /// Conflict default for copy rows whose destination exists.
    pub conflict_policy: ConflictPolicyDto,
    /// Optional schedule.
    pub schedule: Option<SyncScheduleDto>,
    /// Last-run summary.
    pub last_run: Option<SyncRunSummaryDto>,
}

/// A user-named reusable structured search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub struct SavedSearchDto {
    pub id: uuid::Uuid,
    pub name: String,
    pub pinned: bool,
    pub query: SearchQueryDto,
}

/// Versioned global settings. Live workspace content is deliberately absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    /// On-disk schema version.
    pub schema_version: u32,
    /// Application theme.
    pub theme: ThemeDto,
    /// UI language.
    pub language: LanguageDto,
    /// Base font size in CSS pixels.
    pub font_size: u16,
    /// Directory row height in CSS pixels.
    pub row_height: u16,
    /// Timestamp presentation.
    pub date_format: DateFormatDto,
    /// How file names are ordered.
    #[serde(default)]
    pub name_sorting: NameSortingDto,
    /// BCP 47 language tag for `nameSorting: locale`; empty otherwise.
    #[serde(default)]
    pub name_sorting_locale: String,
    /// Largest file, in MiB, read whole to make a thumbnail; formats with a preview are not limited by it.
    #[serde(default = "default_thumbnail_max_source_mib")]
    pub thumbnail_max_source_mib: u32,
    /// Folder listings a disk-usage scan of a remote location may spend (task 0516).
    #[serde(default = "default_remote_scan_listing_budget")]
    pub remote_scan_listing_budget: u32,
    /// Size of the thumbnail cache in MiB.
    #[serde(default = "default_thumbnail_cache_mib")]
    pub thumbnail_cache_mib: u32,
    /// Whether comparison pairs names that differ only in case.
    #[serde(default)]
    pub compare_case: CompareCaseDto,
    /// Modification times closer than this many seconds are equal in a comparison.
    #[serde(default = "default_compare_tolerance_seconds")]
    pub compare_timestamp_tolerance_seconds: u32,
    /// A comparison treats an exact one-hour difference as equal.
    #[serde(default)]
    pub compare_ignore_hour_shift: bool,
    /// Size presentation.
    pub size_format: SizeFormatDto,
    /// Show hidden entries by default.
    pub show_hidden_files: bool,
    /// Keep only navigation, search, workspaces and the command palette in the window toolbar.
    pub compact_toolbar: bool,
    /// Whether an installed `ffmpeg` may convert audio the player cannot play.
    #[serde(default)]
    pub use_system_ffmpeg: bool,
    /// Confirm permanent deletion.
    pub confirm_permanent_delete: bool,
    /// Confirm routine copy, move, and Trash operations before they start.
    pub confirm_file_operations: bool,
    /// Take a photo's sidecars along when it is deleted, moved, renamed or copied.
    pub keep_sidecars_with_photos: bool,
    /// Default operation conflict policy.
    pub default_conflict_policy: ConflictPolicyDto,
    /// Maximum concurrent operations.
    pub operation_concurrency: u16,
    /// Layout inherited by new workspaces.
    pub default_pane_layout: DefaultPaneLayoutDto,
    /// Columns inherited by new tabs.
    pub default_columns: Vec<String>,
    /// Column widths in CSS pixels, keyed by column id, shared by every tab and pane.
    pub column_widths: BTreeMap<String, u32>,
    /// Action-to-shortcut mappings.
    pub keybindings: BTreeMap<String, String>,
    /// Enabled plugin identifiers.
    pub enabled_plugins: Vec<String>,
    /// Non-secret plugin settings keyed by plugin identifier.
    #[schema(value_type = Object)]
    pub plugin_settings: Value,
    /// Optional terminal command.
    pub terminal_command: Option<String>,
    /// External terminals offered by "Open Terminal With...".
    #[serde(default)]
    pub terminal_apps: Vec<TerminalAppDto>,
    /// Templates offered by "New file from template".
    #[serde(default)]
    pub file_templates: Vec<FileTemplateDto>,
    /// Host folder whose text files are also offered as templates (task 0312); `None` disables.
    #[serde(default)]
    pub template_folder: Option<String>,
    /// Optional text-editor command for `core.edit`; `None` uses the platform default.
    pub editor_command: Option<String>,
    /// Locations inherited by new panes.
    pub default_start_locations: Vec<String>,
    /// User-managed named locations, in the order shown by the favourites menu.
    pub favourite_locations: Vec<FavouriteLocationDto>,
    /// Recently visited locations per workspace, newest first.
    pub recent_locations_by_workspace: BTreeMap<String, Vec<LocationDto>>,
    /// User-named reusable multi-rename configurations.
    pub multi_rename_presets: Vec<MultiRenamePresetDto>,
    /// User-named reusable pane filters.
    #[serde(default)]
    pub filter_presets: Vec<FilterPresetDto>,
    /// Saved synchronization profiles.
    #[serde(default)]
    pub sync_profiles: Vec<SyncProfileDto>,
    /// Durable smart folders, ordered with pinned searches first by the UI.
    pub saved_searches: Vec<SavedSearchDto>,
    /// Directory-entry icon set: `"generic"` for the built-in glyphs, or a discovered plugin's id.
    pub icon_theme: String,
    /// Whether the desktop host checks for signed application updates after startup.
    pub check_for_updates_automatically: bool,
    /// Whether update checks also offer beta releases (not yet approved for the stable channel).
    #[serde(default)]
    pub check_for_beta_updates: bool,
    /// Whether F3 opens the viewer in its own window instead of a tab in the active pane.
    pub viewer_in_separate_window: bool,
    /// Whether the view a user picks for a folder is remembered and restored on the next visit
    /// (task 0270). The remembered views themselves are backend-owned and not part of this DTO.
    #[serde(default = "remember_folder_views_default")]
    pub remember_folder_views: bool,
    /// Basemap of the shared map component (task 0275).
    #[serde(default)]
    pub map: MapSettingsDto,
    /// Largest source file, in MiB, that semantic indexing reads; `0` means no limit beyond the
    /// resource profile and the worker's own hard caps.
    #[serde(default = "default_semantic_max_source_mib")]
    pub semantic_max_source_mib: u32,
    /// Indexed roots the corpus-themes view analyses; empty means the whole library (task 0298).
    #[serde(default)]
    pub semantic_theme_root_ids: Vec<String>,
    /// Quick-filter (and type-to-select) match mode; global for every tab (task 0314).
    #[serde(default = "quick_filter_match_mode_default")]
    pub quick_filter_match_mode: QuickFilterMatchModeDto,
    /// Command-block shell integration for new terminals (task 0333).
    #[serde(default = "terminal_shell_integration_default")]
    pub terminal_shell_integration: TerminalShellIntegrationDto,
    /// Whether the terminal assistant (`#` questions, Explain and Fix) is on (task 0336).
    #[serde(default = "terminal_assistant_default")]
    pub terminal_assistant: bool,
    /// Whether the terminal and the active pane keep to the same folder.
    #[serde(default = "terminal_follow_pane_default")]
    pub terminal_follow_pane: bool,
    /// Lines the embedded terminal keeps above the screen.
    #[serde(default = "terminal_scrollback_default")]
    pub terminal_scrollback: u32,
    /// Largest file the in-app editor opens, in MiB (task 0512).
    #[serde(default = "editor_max_file_mb_default")]
    pub editor_max_file_mb: u32,
    /// Largest text file the file comparison reads, in MiB (task 0513).
    #[serde(default = "diff_max_file_mb_default")]
    pub diff_max_file_mb: u32,
    /// Whether the editor closes brackets and quotes as they are typed.
    #[serde(default = "editor_preference_default")]
    pub editor_auto_close_brackets: bool,
    /// Whether the editor marks spaces and tabs.
    #[serde(default = "editor_preference_default")]
    pub editor_show_whitespace: bool,
    /// Whether the editor suggests words from the document while typing.
    #[serde(default = "editor_preference_default")]
    pub editor_autocomplete: bool,
    /// Whether strictly read-only commands the assistant proposes run without asking.
    #[serde(default = "terminal_auto_run_read_only_default")]
    pub terminal_auto_run_read_only: bool,
    /// Whether the assistant may create files (after approval, task 0338).
    #[serde(default = "terminal_allow_file_writes_default")]
    pub terminal_allow_file_writes: bool,
    /// Whether the assistants may read public web pages (task 0363).
    #[serde(default = "assistant_web_access_default")]
    pub assistant_web_access: bool,
    /// Whether summaries of assistant sessions are kept in the notes folder (task 0358).
    #[serde(default)]
    pub assistant_session_memory: bool,
    /// Whether the assistants count how their tool calls go (task 0408): names and counts only,
    /// kept on this device.
    #[serde(default = "agent_friction_stats_default")]
    pub agent_friction_stats: bool,
    /// Whether the assistants learn lessons into the notes folder (task 0410).
    #[serde(default)]
    pub agent_lessons: bool,
    /// Whether learned lessons start active instead of proposed (task 0410).
    #[serde(default)]
    pub agent_lessons_auto_activate: bool,
    /// Whether the function-key bar is hidden while the terminal is open.
    #[serde(default = "terminal_hide_function_keys_default")]
    pub terminal_hide_function_keys: bool,
    /// Milliseconds a drag hovers before it opens the folder, tab or breadcrumb under it; 0 is
    /// off (task 0528).
    #[serde(default = "spring_load_delay_ms_default")]
    pub spring_load_delay_ms: u32,
    /// Whether the function-key bar (F1-F8) is shown.
    #[serde(default = "show_function_keys_default")]
    pub show_function_keys: bool,
    /// Whether the Network section browses the local network (sends multicast).
    #[serde(default)]
    pub network_discovery_enabled: bool,
    /// Picture captions under grid tiles and hover tooltips (task 0347).
    #[serde(default)]
    pub picture_info: PictureInfoSettingsDto,
    /// The directory-tree sidebar (task 0517).
    #[serde(default)]
    pub directory_tree: DirectoryTreeSettingsDto,
    /// The lightbox (photo list view) preferences.
    #[serde(default)]
    pub lightbox: LightboxSettingsDto,
    /// The document hub virtual folder (task 0357).
    #[serde(default)]
    pub document_hub: DocumentHubSettingsDto,
    /// MCP servers whose tools the agent may use (task 0370).
    #[serde(default)]
    pub mcp_servers: Vec<McpServerSettingsDto>,
    /// Source tools above which the assistants search them instead of listing them all; 0 lists
    /// them all (task 0470).
    #[serde(default = "mcp_tool_search_threshold_default")]
    pub mcp_tool_search_threshold: u32,
    /// What the assistants may do without asking (task 0391).
    #[serde(default)]
    pub agent_permissions: AgentPermissionSettingsDto,
    /// Photo tags and caption reuse (task 0433).
    #[serde(default)]
    pub photo_tags: PhotoTagSettingsDto,
    /// The person's own colour themes (task 0511).
    #[serde(default)]
    pub themes: ThemeSettingsDto,
    /// Saved image batch actions (task 0536).
    #[serde(default)]
    pub image_presets: Vec<ImagePresetDto>,
}

/// A named image transform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImagePresetDto {
    /// Shown in the dialog and the command palette.
    pub name: String,
    /// The options of a `transformImages` operation.
    pub transform: crate::ImageTransformDto,
}

/// What a photo label of the tagger is about (task 0433).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhotoLabelGroupDto {
    /// Where or what kind of place.
    Scene,
    /// Something in the photo.
    Object,
    /// What happened.
    Event,
    /// A kind of document.
    DocumentType,
    /// Memes and picture messages.
    Messaging,
    /// Screenshots.
    Screenshot,
}

/// A label the person added to the photo tagger's vocabulary (task 0433).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoLabelSettingDto {
    /// The label as embedded and stored as a tag.
    pub text: String,
    /// The group whose threshold applies.
    pub group: PhotoLabelGroupDto,
}

/// Photo tags and caption reuse from the photo embeddings (task 0433).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoTagSettingsDto {
    /// Labels added to the built-in vocabulary.
    #[serde(default)]
    pub labels: Vec<PhotoLabelSettingDto>,
    /// Minutes within which a near-duplicate photo reuses a caption; 0 switches reuse off.
    #[serde(default = "default_caption_reuse_window_minutes")]
    pub caption_reuse_window_minutes: u32,
}

fn default_caption_reuse_window_minutes() -> u32 {
    60
}

impl Default for PhotoTagSettingsDto {
    fn default() -> Self {
        Self {
            labels: Vec::new(),
            caption_reuse_window_minutes: default_caption_reuse_window_minutes(),
        }
    }
}

/// How much an assistant may do without asking, before rules (task 0391).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AgentPermissionModeDto {
    /// Read-only: looking things up runs; changes and commands are refused.
    Plan,
    /// Looking things up runs; everything else asks.
    #[default]
    Ask,
    /// Also changes files in the working folder without asking.
    AcceptEdits,
    /// Runs everything without asking, except tools from outside the app.
    Auto,
}

/// What a permission rule decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AgentPermissionDto {
    /// Runs without asking.
    Allow,
    /// Asks the person.
    Ask,
    /// Does not run.
    Deny,
}

/// One permission rule: tool name glob, optional subject glob, decision. `*` matches any run of
/// characters, `?` one. `deny` wins over `ask`, `ask` over `allow`, any rule over the mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentPermissionRuleDto {
    /// The tool names it covers (`edit_file`, `github__*`, `*`).
    pub tool: String,
    /// The subjects it covers: paths, a command line or a URL (`*.env`, `git status*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// What it decides.
    pub permission: AgentPermissionDto,
    /// Whether the person accepted it from an approval prompt (task 0409), so lists can mark it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub learned: bool,
}

/// The default permission mode and the rules (task 0391).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPermissionSettingsDto {
    /// The mode a new conversation or terminal session starts in.
    pub default_mode: AgentPermissionModeDto,
    /// The rules.
    pub rules: Vec<AgentPermissionRuleDto>,
    /// Whether the assistants may run commands themselves (task 0392).
    pub allow_commands: bool,
    /// Whether a harmless command inside the operating-system sandbox runs without approval
    /// (task 0476).
    pub sandboxed_auto: bool,
    /// Whether the model may write a script that calls the read-only tools (task 0469).
    pub run_code: bool,
    /// The address of a SearXNG instance for `web_search`; empty hides the tool (task 0472).
    pub web_search_url: String,
    /// Approvals of the same kind of call after which an approval prompt offers a rule (task
    /// 0409); 0 never offers one.
    pub rule_suggestion_threshold: u32,
}

impl Default for AgentPermissionSettingsDto {
    fn default() -> Self {
        Self {
            default_mode: AgentPermissionModeDto::default(),
            rules: Vec::new(),
            allow_commands: false,
            sandboxed_auto: false,
            run_code: false,
            web_search_url: String::new(),
            rule_suggestion_threshold: 3,
        }
    }
}

/// A secret value of an MCP server: the variable or header it is for, and the credential store's
/// reference to it. The value itself is never sent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct McpSecretSettingDto {
    /// The environment variable or HTTP header the value goes into.
    pub name: String,
    /// The credential reference returned when the value was stored.
    pub secret: Uuid,
}

/// How an MCP server is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpTransportSettingsDto {
    /// A program the backend starts, which talks over standard input and output.
    Stdio {
        /// The program.
        command: String,
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
        /// Environment values, held in the credential store.
        #[serde(default)]
        env: Vec<McpSecretSettingDto>,
    },
    /// A server reached over streamable HTTP.
    Http {
        /// The endpoint.
        url: String,
        /// Headers sent with every request, held in the credential store.
        #[serde(default)]
        headers: Vec<McpSecretSettingDto>,
    },
}

/// One configured MCP server (task 0370).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct McpServerSettingsDto {
    /// Names its tools: letters, digits, `_` and `-`.
    pub name: String,
    /// How to reach it.
    pub transport: McpTransportSettingsDto,
    /// Whether the app connects to it. Off for a new server.
    #[serde(default)]
    pub enabled: bool,
    /// Whether its read-only tools may run without asking.
    #[serde(default)]
    pub trusted: bool,
    /// How long a call may stay silent before it is given up, in seconds (5 to 1800); progress the
    /// server reports starts the wait over.
    #[serde(default = "mcp_call_timeout_default")]
    pub call_timeout_seconds: u32,
}

const fn mcp_call_timeout_default() -> u32 {
    60
}

/// What the document hub virtual folder collects (task 0357).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocumentHubSettingsDto {
    /// Extensions to include, lower case, without the dot.
    pub extensions: Vec<String>,
    /// Folder searched recursively; `~` is the home folder.
    #[serde(
        alias = "basePath",
        deserialize_with = "fm_domain::deserialize_hub_base_paths"
    )]
    pub base_paths: Vec<String>,
    /// Case-insensitive names and glob patterns to skip during the scan.
    #[serde(default = "default_hub_excluded_file_names")]
    pub excluded_file_names: Vec<String>,
    /// Case-insensitive names and glob patterns to skip during the scan.
    #[serde(default = "default_hub_excluded_directory_names")]
    pub excluded_directory_names: Vec<String>,
    /// Whether the hub scans hidden files and directories.
    #[serde(default)]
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
        "copilot-worktrees",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// Mirrors `fm_settings::DocumentHubSettings::default()`; a test in `fm-application` keeps the two
/// in step.
impl Default for DocumentHubSettingsDto {
    fn default() -> Self {
        Self {
            extensions: [
                "pdf", "docx", "doc", "pptx", "ppt", "xlsx", "xls", "odt", "ods", "odp", "rtf",
                "txt", "md", "epub",
            ]
            .iter()
            .map(|extension| (*extension).to_owned())
            .collect(),
            base_paths: vec!["~".to_owned()],
            excluded_file_names: default_hub_excluded_file_names(),
            excluded_directory_names: default_hub_excluded_directory_names(),
            show_hidden: false,
        }
    }
}

/// Lightbox preferences (see `fm_settings::LightboxSettings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LightboxSettingsDto {
    /// Whether the photo's caption shows under the picture.
    pub captions_visible: bool,
    /// Caption size as a percentage of the default.
    pub caption_scale_percent: u32,
    /// Whether the thumbnail strip shows in the lightbox.
    pub thumbnails_visible: bool,
    /// Slideshow time per photo, in milliseconds.
    pub slideshow_interval_ms: u32,
    /// Whether rating or flagging a photo moves on to the next one.
    #[serde(default)]
    pub advance_after_rating: bool,
}

/// Mirrors `fm_settings::LightboxSettings::default()`; a test in `fm-application` keeps them in step.
impl Default for LightboxSettingsDto {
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

/// Which picture facts grid tiles and hover tooltips show (task 0347).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PictureInfoSettingsDto {
    /// Field ids shown under a grid tile's name; empty shows only the name. Ids the frontend does
    /// not know are ignored.
    pub caption_fields: Vec<String>,
    /// Whether hovering a grid tile shows the picture tooltip.
    pub tooltip_enabled: bool,
    /// Hover time before the tooltip appears, in milliseconds.
    pub tooltip_delay_ms: u32,
    /// Field ids listed in the tooltip's table.
    pub tooltip_fields: Vec<String>,
}

/// The open folders of one directory-tree root (task 0517).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TreeExpansionDto {
    /// The root's URI, or `all` for the all-locations tree.
    pub root: String,
    /// URIs of the expanded folders.
    pub uris: Vec<String>,
}

/// Directory-tree sidebar preferences (task 0517).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectoryTreeSettingsDto {
    /// Whether the tree lists favourites, volumes, connections and open archives.
    pub all_locations: bool,
    /// Remembered expansion, most recently changed last.
    pub expanded: Vec<TreeExpansionDto>,
}

/// Mirrors `fm_settings::PictureInfoSettings::default()`; a test in `fm-application` keeps the two
/// in step.
impl Default for PictureInfoSettingsDto {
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

const fn default_remote_scan_listing_budget() -> u32 {
    20_000
}

const fn default_thumbnail_max_source_mib() -> u32 {
    25
}

const fn default_thumbnail_cache_mib() -> u32 {
    1024
}

const fn default_semantic_max_source_mib() -> u32 {
    64
}

/// Where basemap imagery comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MapBasemapKindDto {
    /// A raster tile URL template, fetched by the backend.
    Raster,
    /// A MapLibre style URL fetched directly by the web view.
    Style,
    /// A local raster PMTiles file read through the VFS.
    Pmtiles,
}

/// Who answers a place search on the map (task 0532).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MapGeocoderDto {
    /// No place search.
    None,
    /// The public Photon service.
    Photon,
    /// A Photon-compatible service.
    Custom,
}

/// Map component settings (task 0275). Only the fields of the selected `basemapKind` are used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MapSettingsDto {
    /// Whether requests to remote tile or style hosts are allowed at all.
    pub online_tiles: bool,
    /// Selected basemap kind.
    pub basemap_kind: MapBasemapKindDto,
    /// Raster tile template with `{z}`, `{x}` and `{y}`.
    pub url_template: String,
    /// MapLibre style document URL.
    pub style_url: String,
    /// Local `.pmtiles` file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pmtiles_location: Option<LocationDto>,
    /// Attribution text shown on the map.
    pub attribution: String,
    /// Highest zoom level a raster provider serves.
    pub max_zoom: u8,
    /// Remote host that receives requests for the selected basemap; read-only, derived by the
    /// backend. Absent for local files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_host: Option<String>,
    /// Who answers a place search; only used while `onlineTiles` is on.
    pub geocoder: MapGeocoderDto,
    /// Search endpoint of a custom geocoder.
    pub geocoder_url: String,
}

impl Default for MapSettingsDto {
    fn default() -> Self {
        Self {
            online_tiles: true,
            basemap_kind: MapBasemapKindDto::Raster,
            url_template: "https://maps.wikimedia.org/osm-intl/{z}/{x}/{y}.png?lang=en".to_owned(),
            style_url: String::new(),
            pmtiles_location: None,
            attribution: "\u{a9} OpenStreetMap contributors, tiles © Wikimedia".to_owned(),
            max_zoom: 19,
            remote_host: Some("maps.wikimedia.org".to_owned()),
            geocoder: MapGeocoderDto::Photon,
            geocoder_url: String::new(),
        }
    }
}

fn remember_folder_views_default() -> bool {
    true
}

/// Where an entry offered by "New file from template" comes from (task 0312).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileTemplateSourceDto {
    /// Built-in or user-edited templates stored in settings.
    App,
    /// A text file in the user's template folder.
    Folder,
    /// A template contributed by an enabled plugin.
    Plugin,
}

/// One template offered by "New file from template", across every source (task 0312).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTemplateEntryDto {
    /// Unique across sources: plain for app templates, `folder:<file>`, `plugin:<plugin>:<id>`.
    pub id: String,
    /// User-visible name in the template picker.
    pub label: String,
    /// Suggested name of the created file, including its extension.
    pub file_name: String,
    /// Initial file content; `{date}` and `{name}` are filled in on creation.
    pub body: String,
    /// Which source offered this entry.
    pub source: FileTemplateSourceDto,
    /// The template folder's name for `folder` entries, the plugin's name for `plugin` entries.
    pub source_name: Option<String>,
    /// Whether the created file opens in an editor; `false` leaves it closed.
    pub open_in_editor: bool,
}
