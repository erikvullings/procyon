import type { ThemeSettings } from '../themes/custom-theme';
import type { ThemeSetting } from '../themes/theme-registry';
import type { ComparisonCriteria, SyncMode } from './comparison';
import type { ImagePreset } from './image-transform';
import type { Location } from './location';
import type { McpServerSettings } from './mcp';
import type { SavedSearch } from './search';

/** A user-named provider-neutral favourite location. */
export interface FavouriteLocation {
  readonly label: string;
  readonly location: Location;
}

export type MultiRenameCaseTransform = 'unchanged' | 'upper' | 'lower' | 'title';

export interface MultiRenameSequence {
  readonly start: number;
  readonly step: number;
  readonly padding: number;
}

export interface MultiRenameRules {
  readonly search: string;
  readonly replace: string;
  readonly useRegex: boolean;
  readonly nameMask: string;
  readonly extensionMask: string;
  readonly sequence: MultiRenameSequence;
  readonly caseTransform: MultiRenameCaseTransform;
}

export interface MultiRenamePreset {
  readonly name: string;
  readonly rules: MultiRenameRules;
}

export type FilterKind = 'any' | 'file' | 'directory' | 'symlink';
export type FilterToggle = 'any' | 'only' | 'exclude';

/** Structured pane-filter criteria; applied to the loaded directory listing only (task 0169). */
export interface FilterCriteria {
  /** `;`-separated name masks (substring or `*`/`?` glob). */
  readonly name: string;
  readonly kind: FilterKind;
  readonly minSize: number | null;
  readonly maxSize: number | null;
  readonly modifiedWithinDays: number | null;
  readonly modifiedOlderThanDays: number | null;
  readonly hidden: FilterToggle;
  readonly executable: FilterToggle;
}

export interface FilterPreset {
  readonly name: string;
  readonly criteria: FilterCriteria;
}

/** Whether a scheduled synchronization run needs a human before anything changes (task 0161). */
/** How the quick filter and keyboard type-to-select match entry names (task 0314). Global, so one
 * choice applies to every tab. */
export type QuickFilterMatchMode = 'fuzzy' | 'contains';

/** Command-block shell integration for new terminals (task 0333); `unset` asks once. */
export type TerminalShellIntegration = 'unset' | 'enabled' | 'disabled';

export const DEFAULT_QUICK_FILTER_MATCH_MODE: QuickFilterMatchMode = 'fuzzy';

export type SyncScheduleConfirmation = 'required' | 'autoApplyAdditions';

/** Opt-in schedule; fires only while the app is running. */
export interface SyncSchedule {
  readonly enabled: boolean;
  readonly intervalMinutes: number;
  readonly confirmation: SyncScheduleConfirmation;
}

export type SyncRunTrigger = 'manual' | 'scheduled';
export type SyncRunOutcome = 'planned' | 'applied' | 'upToDate' | 'dismissed' | 'failed';

/** Summary of a profile's most recent run. */
export interface SyncRunSummary {
  /** RFC 3339 timestamp. */
  readonly at: string;
  readonly trigger: SyncRunTrigger;
  readonly outcome: SyncRunOutcome;
  readonly plannedItems: number;
  readonly appliedItems: number;
  readonly message: string | null;
}

/**
 * A named synchronization pair (task 0161): saved input to the comparison and sync-plan
 * services. Locations are provider-neutral; credentials and connection tokens are never stored.
 */
export interface SyncProfile {
  readonly id: string;
  readonly name: string;
  readonly left: Location;
  readonly right: Location;
  readonly mode: SyncMode;
  readonly criteria: ComparisonCriteria;
  readonly showHidden: boolean;
  /** Glob patterns a path must match; empty admits every path. */
  readonly include: readonly string[];
  /** Glob patterns whose matches are never planned. */
  readonly exclude: readonly string[];
  readonly conflictPolicy:
    | 'ask'
    | 'overwrite'
    | 'keepBoth'
    | 'skip'
    | 'overwriteOlder'
    | 'overwriteIfSizeDiffers';
  readonly schedule: SyncSchedule | null;
  readonly lastRun: SyncRunSummary | null;
}

/** An external terminal application: a display name and the command the host launches. */
export interface TerminalApp {
  readonly name: string;
  readonly command: string;
}

/** A file template offered by "New file from template" (task 0312). */
export interface FileTemplate {
  readonly id: string;
  readonly label: string;
  /** Suggested name of the created file, including its extension. */
  readonly fileName: string;
  /** Initial content; `{date}` and `{name}` are filled in on creation. */
  readonly body: string;
  readonly enabled: boolean;
  /** Whether the created file opens in an editor; `false` leaves it closed. */
  readonly openInEditor: boolean;
}

/** Where an entry offered by "New file from template" comes from (task 0312). */
export type FileTemplateSource = 'app' | 'folder' | 'plugin';

/** One template offered by "New file from template", across every source (task 0312). */
export interface FileTemplateEntry {
  readonly id: string;
  readonly label: string;
  readonly fileName: string;
  readonly body: string;
  readonly source: FileTemplateSource;
  /** Folder name for `folder` entries, plugin name for `plugin` entries. */
  readonly sourceName: string | null;
  /** Whether the created file opens in an editor; `false` leaves it closed. */
  readonly openInEditor: boolean;
}

/** Which picture facts grid tiles and hover tooltips show (task 0347). Ids the field registry
 * does not know are ignored. */
export interface PictureInfoSettings {
  /** Fields shown as extra lines under a grid tile's name; empty shows only the name. */
  readonly captionFields: readonly string[];
  readonly tooltipEnabled: boolean;
  /** Hover time before the tooltip appears, in milliseconds. */
  readonly tooltipDelayMs: number;
  /** Fields listed in the tooltip's table. */
  readonly tooltipFields: readonly string[];
}

/** The folders open under one directory-tree root (task 0517). */
export interface TreeExpansion {
  /** The root's URI, or `all` for the all-locations tree. */
  readonly root: string;
  readonly uris: readonly string[];
}

/** Mirrors `fm_settings::DirectoryTreeSettings`. */
export interface DirectoryTreeSettings {
  /** Lists favourites, volumes, connections and open archives instead of one root. */
  readonly allLocations: boolean;
  readonly expanded: readonly TreeExpansion[];
}

export const DEFAULT_DIRECTORY_TREE_SETTINGS: DirectoryTreeSettings = {
  allLocations: false,
  expanded: [],
};

/** Lightbox preferences (F3 photo list view). Mirrors `fm_settings::LightboxSettings`. */
export interface LightboxSettings {
  /** Whether the photo's caption shows under the picture. */
  readonly captionsVisible: boolean;
  /** Caption size as a percentage of the default. */
  readonly captionScalePercent: number;
  /** Whether the thumbnail strip shows in the lightbox. */
  readonly thumbnailsVisible: boolean;
  /** Slideshow time per photo, in milliseconds. */
  readonly slideshowIntervalMs: number;
  /** Whether rating, flagging or labelling a photo moves on to the next one (task 0518). */
  readonly advanceAfterRating: boolean;
}

export const DEFAULT_LIGHTBOX_SETTINGS: LightboxSettings = {
  captionsVisible: true,
  captionScalePercent: 100,
  thumbnailsVisible: false,
  slideshowIntervalMs: 4500,
  advanceAfterRating: false,
};

/** Mirrors the backend default: size and dimensions under thumbnails, tooltip after 600 ms. */
export const DEFAULT_PICTURE_INFO_SETTINGS: PictureInfoSettings = {
  captionFields: ['size', 'dimensions'],
  tooltipEnabled: true,
  tooltipDelayMs: 600,
  tooltipFields: [
    'size',
    'dimensions',
    'modified',
    'dateTaken',
    'camera',
    'aperture',
    'shutterSpeed',
    'iso',
    'exposureBias',
    'focalLength',
    'whiteBalance',
    'flash',
    'rating',
    'title',
    'artist',
    'album',
    'genre',
    'year',
    'track',
    'duration',
    'bitrate',
    'sampleRate',
    'audioFormat',
    'frameRate',
    'videoCodec',
  ],
};

/** What the "Document hub" virtual folder collects (task 0357). */
/** What a photo label of the tagger is about (task 0433). */
export type PhotoLabelGroup =
  | 'scene'
  | 'object'
  | 'event'
  | 'documentType'
  | 'messaging'
  | 'screenshot';

/** All label groups, in the order the editor offers them. */
export const PHOTO_LABEL_GROUPS: readonly PhotoLabelGroup[] = [
  'scene',
  'object',
  'event',
  'documentType',
  'messaging',
  'screenshot',
];

/** A label the person added to the vocabulary of the photo tagger. */
export interface PhotoLabelSetting {
  /** Embedded as written (English works best) and stored as the tag. */
  readonly text: string;
  readonly group: PhotoLabelGroup;
}

/** Photo tags and caption reuse from the photo embeddings (task 0433). */
export interface PhotoTagSettings {
  readonly labels: readonly PhotoLabelSetting[];
  /** Minutes within which a near-duplicate photo reuses a caption; 0 switches reuse off. */
  readonly captionReuseWindowMinutes: number;
}

/** Mirrors the backend default. */
export const DEFAULT_PHOTO_TAG_SETTINGS: PhotoTagSettings = {
  labels: [],
  captionReuseWindowMinutes: 60,
};

export interface DocumentHubSettings {
  readonly showHidden: boolean;
  readonly excludedFileNames: readonly string[];
  readonly excludedDirectoryNames: readonly string[];
  /** Extensions to include, lower case, without the dot. */
  readonly extensions: readonly string[];
  /** Folders searched recursively; `~` is the home folder. */
  readonly basePaths: readonly string[];
}

/** How much an assistant may do without asking, before rules (task 0391). */
export type AgentPermissionMode = 'plan' | 'ask' | 'acceptEdits' | 'auto';

/** Every permission mode, from the most to the least careful. */
export const AGENT_PERMISSION_MODES: readonly AgentPermissionMode[] = [
  'plan',
  'ask',
  'acceptEdits',
  'auto',
];

/** What a permission rule decides. */
export type AgentPermission = 'allow' | 'ask' | 'deny';

/**
 * One permission rule: a tool name glob, an optional subject glob (paths, command line, URL), and
 * its decision. `*` matches any run of characters, `?` one; deny wins over ask, ask over allow.
 */
export interface AgentPermissionRule {
  readonly tool: string;
  readonly pattern?: string | undefined;
  readonly permission: AgentPermission;
  /** Accepted from an approval prompt rather than written by the person (task 0409). */
  readonly learned?: boolean | undefined;
}

/** The default permission mode of new conversations and the person's rules (task 0391). */
export interface AgentPermissionSettings {
  readonly defaultMode: AgentPermissionMode;
  readonly rules: readonly AgentPermissionRule[];
  /** Whether the assistants may run commands themselves (task 0392); off by default. */
  readonly allowCommands: boolean;
  /** Whether a harmless command inside the operating-system sandbox runs without asking (0476). */
  readonly sandboxedAuto: boolean;
  /** Whether the model may write a script that calls the read-only tools (task 0469). */
  readonly runCode: boolean;
  /** The address of a SearXNG instance for `web_search`; empty hides the tool (task 0472). */
  readonly webSearchUrl: string;
  /** Approvals of the same kind of call after which a rule is offered; 0 never offers (0409). */
  readonly ruleSuggestionThreshold: number;
}

/** Mirrors the backend default: ask before anything but looking things up, no rules. */
export const DEFAULT_AGENT_PERMISSIONS: AgentPermissionSettings = {
  defaultMode: 'ask',
  rules: [],
  allowCommands: false,
  sandboxedAuto: false,
  runCode: false,
  webSearchUrl: '',
  ruleSuggestionThreshold: 3,
};

/** Mirrors the backend default: common office and text documents under the home folder. */
export const DEFAULT_DOCUMENT_HUB_SETTINGS: DocumentHubSettings = {
  showHidden: false,
  extensions: [
    'pdf',
    'docx',
    'doc',
    'pptx',
    'ppt',
    'xlsx',
    'xls',
    'odt',
    'ods',
    'odp',
    'rtf',
    'txt',
    'md',
    'epub',
  ],
  basePaths: ['~'],
  excludedFileNames: ['README.md', 'LICENSE.txt', 'LICENSE.md', 'COPYING.txt'],
  excludedDirectoryNames: [
    'node_modules',
    '.venv',
    '.git',
    '.hg',
    '.svn',
    '__pycache__',
    'Caches',
    'AppData',
    'copilot-worktrees',
  ],
};

/** Versioned application-wide settings returned by both backend transports. */
export interface Settings {
  readonly schemaVersion: number;
  readonly theme: ThemeSetting;
  /** The person's own themes; absent in settings saved before they existed. */
  readonly themes?: ThemeSettings;
  /** Saved image batch actions (task 0536). */
  readonly imagePresets?: ImagePreset[];
  readonly language: 'en' | 'nl' | 'de' | 'fr' | 'es' | 'it' | 'pt' | 'pl';
  readonly fontSize: number;
  readonly rowHeight: number;
  readonly dateFormat: 'short' | 'medium' | 'iso';
  /** How names are ordered; absent in settings saved before the choice existed (interface). */
  readonly nameSorting?: 'interface' | 'binary' | 'locale';
  /** Language tag used when `nameSorting` is `locale`. */
  readonly nameSortingLocale?: string;
  /** Largest file, in MiB, read whole to make a thumbnail (task 0500). */
  readonly thumbnailMaxSourceMib?: number;
  /** Folder listings a disk-usage scan of a remote location may spend (task 0516). */
  readonly remoteScanListingBudget?: number;
  /** Size of the thumbnail cache in MiB (task 0500). */
  readonly thumbnailCacheMib?: number;
  /** Whether a comparison pairs names that differ only in case (task 0514). */
  readonly compareCase?: 'auto' | 'ignore' | 'match';
  /** Modification times closer than this many seconds are equal in a comparison. */
  readonly compareTimestampToleranceSeconds?: number;
  /** A comparison treats an exact one-hour difference as equal. */
  readonly compareIgnoreHourShift?: boolean;
  readonly sizeFormat: 'binary' | 'decimal' | 'bytes';
  readonly showHiddenFiles: boolean;
  /** Whether an installed `ffmpeg` may convert audio the video player cannot play. */
  readonly useSystemFfmpeg?: boolean;
  readonly compactToolbar: boolean;
  readonly confirmPermanentDelete: boolean;
  readonly confirmFileOperations: boolean;
  readonly keepSidecarsWithPhotos: boolean;
  readonly defaultConflictPolicy:
    | 'ask'
    | 'overwrite'
    | 'keepBoth'
    | 'skip'
    | 'overwriteOlder'
    | 'overwriteIfSizeDiffers';
  readonly operationConcurrency: number;
  readonly defaultPaneLayout: 'dual' | 'single';
  readonly defaultColumns: readonly string[];
  /** Column widths, keyed by column id, shared by every tab and pane rather than persisted per
   * tab - resizing a column in one tab is expected to apply everywhere. */
  readonly columnWidths: Readonly<Record<string, number>>;
  readonly keybindings: Readonly<Record<string, string>>;
  readonly enabledPlugins: readonly string[];
  readonly pluginSettings: Readonly<Record<string, unknown>>;
  readonly terminalCommand: string | null;
  /** External terminals offered by "Open Terminal With..." (task 0127). */
  readonly terminalApps: readonly TerminalApp[];
  /** Templates offered by "New file from template" (task 0312). */
  readonly fileTemplates: readonly FileTemplate[];
  /** Host folder whose text files are also offered as templates (task 0312); `null` disables. */
  readonly templateFolder: string | null;
  readonly editorCommand: string | null;
  readonly defaultStartLocations: readonly string[];
  readonly favouriteLocations: readonly FavouriteLocation[];
  readonly recentLocationsByWorkspace: Readonly<Record<string, readonly Location[]>>;
  readonly multiRenamePresets: readonly MultiRenamePreset[];
  readonly filterPresets: readonly FilterPreset[];
  readonly syncProfiles: readonly SyncProfile[];
  readonly savedSearches: readonly SavedSearch[];
  readonly iconTheme: string;
  readonly checkForUpdatesAutomatically: boolean;
  /** Update checks also offer beta releases not yet approved for the stable channel. */
  readonly checkForBetaUpdates: boolean;
  /** Opens F3 in its own window instead of a tab in the active pane. */
  readonly viewerInSeparateWindow: boolean;
  /** Picture captions under grid tiles and hover tooltips (task 0347). */
  readonly pictureInfo: PictureInfoSettings;
  readonly directoryTree: DirectoryTreeSettings;
  /** The lightbox (photo list view): captions, thumbnails and the slideshow pace, for every folder. */
  readonly lightbox: LightboxSettings;
  readonly documentHub: DocumentHubSettings;
  /** Photo tag labels and caption reuse (task 0433). */
  readonly photoTags: PhotoTagSettings;
  /** Largest source file semantic indexing reads, in MiB; 0 means no limit. */
  readonly semanticMaxSourceMib: number;
  /** Indexed roots the themes view analyses; empty means the whole library (task 0298). */
  readonly semanticThemeRootIds: string[];
  /** Quick-filter (and type-to-select) match mode; global for every tab (task 0314). */
  readonly quickFilterMatchMode: QuickFilterMatchMode;
  /** Command-block shell integration for new terminal sessions (task 0333). */
  readonly terminalShellIntegration: TerminalShellIntegration;
  /** Whether the terminal assistant (`#` questions, Explain and Fix) is on (task 0336). */
  readonly terminalAssistant: boolean;
  /** Whether the terminal and the active pane keep to the same folder. */
  readonly terminalFollowPane: boolean;
  /** Lines the terminal keeps above the screen (task 0515). */
  readonly terminalScrollback: number;
  /** Largest file the in-app editor opens, in MiB. */
  readonly editorMaxFileMb: number;
  /** Largest text file the file comparison reads, in MiB (task 0513). */
  readonly diffMaxFileMb: number;
  readonly editorAutoCloseBrackets: boolean;
  readonly editorShowWhitespace: boolean;
  readonly editorAutocomplete: boolean;
  /** Whether strictly read-only commands the assistant proposes run without asking. */
  readonly terminalAutoRunReadOnly: boolean;
  /** Whether the assistant may create files after approval (task 0338). */
  readonly terminalAllowFileWrites: boolean;
  /** Whether the assistants may read public web pages (task 0363). */
  readonly assistantWebAccess: boolean;
  /** Whether summaries of assistant sessions are kept in the notes folder (task 0358). */
  readonly assistantSessionMemory: boolean;
  /** Whether the assistants count how their tool calls go (names and counts only, task 0408). */
  readonly agentFrictionStats: boolean;
  /** Whether the assistants learn lessons into the notes folder and use them as hints (task 0410). */
  readonly agentLessons: boolean;
  /** Whether lessons learned from recoveries start active instead of proposed (task 0410). */
  readonly agentLessonsAutoActivate: boolean;
  /** Whether the function-key bar is hidden while the terminal is open. */
  readonly terminalHideFunctionKeys: boolean;
  /** Milliseconds a drag hovers before it opens what is under it; 0 is off (task 0528). */
  readonly springLoadDelayMs: number;
  /** Whether the function-key bar (F1-F8) is shown. */
  readonly showFunctionKeys: boolean;
  /** Browse the local network for servers (sends multicast; task 0541). */
  readonly networkDiscoveryEnabled: boolean;
  /** MCP servers whose tools the agent may use (task 0370). */
  readonly mcpServers: readonly McpServerSettings[];
  /** Tools above which the assistants search them instead of seeing them all (task 0470). */
  readonly mcpToolSearchThreshold: number;
  /** What the assistants may do without asking (task 0391). */
  readonly agentPermissions: AgentPermissionSettings;
  /** Remembers and restores the view (sort, columns, mode) chosen for each folder (task 0270). */
  readonly rememberFolderViews: boolean;
  /** Basemap of the shared map component (task 0275). */
  readonly map: MapSettings;
}

export type MapBasemapKind = 'raster' | 'style' | 'pmtiles';

export type MapGeocoder = 'none' | 'photon' | 'custom';

/** Where the map component gets its imagery. Only the fields of `basemapKind` are used. */
export interface MapSettings {
  /** Whether requests to remote tile or style hosts are allowed at all. */
  readonly onlineTiles: boolean;
  readonly basemapKind: MapBasemapKind;
  /** Raster tile template with `{z}`, `{x}` and `{y}`; fetched by the backend. */
  readonly urlTemplate: string;
  /** MapLibre style URL, fetched directly by the web view. */
  readonly styleUrl: string;
  /** Local `.pmtiles` raster archive. */
  readonly pmtilesLocation?: Location | null;
  readonly attribution: string;
  readonly maxZoom: number;
  /** Host that receives requests for the selected basemap, derived by the backend. */
  readonly remoteHost?: string | null;
  /** Who answers a place search; only used while `onlineTiles` is on. */
  readonly geocoder: MapGeocoder;
  /** Search endpoint of a custom geocoder. */
  readonly geocoderUrl: string;
}
