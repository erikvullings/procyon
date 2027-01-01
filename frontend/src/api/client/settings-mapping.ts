import { DEFAULT_MAP_SETTINGS } from '../../features/map/map-settings';
import type {
  Location as FileLocation,
  McpSecretSetting,
  McpServerSettings,
  SearchQuery,
  Settings,
} from '../../models';
import type { ImagePreset } from '../../models/image-transform';
import type {
  AgentPermission,
  AgentPermissionSettings,
  FilterCriteria,
  SyncProfile,
} from '../../models/settings';
import {
  AGENT_PERMISSION_MODES,
  DEFAULT_AGENT_PERMISSIONS,
  DEFAULT_DIRECTORY_TREE_SETTINGS,
  DEFAULT_DOCUMENT_HUB_SETTINGS,
  DEFAULT_LIGHTBOX_SETTINGS,
  DEFAULT_PHOTO_TAG_SETTINGS,
  DEFAULT_PICTURE_INFO_SETTINGS,
  DEFAULT_QUICK_FILTER_MATCH_MODE,
} from '../../models/settings';
import type { ThemeSettings } from '../../themes/custom-theme';
import type { AgentPermissionSettingsDto } from '../generated/models/agentPermissionSettingsDto';
import type { FilterCriteriaDto } from '../generated/models/filterCriteriaDto';
import type { ImagePresetDto } from '../generated/models/index.ts';
import type { McpServerSettingsDto } from '../generated/models/mcpServerSettingsDto';
import type { SearchScopeDto } from '../generated/models/searchScopeDto';
import type { SettingsDto } from '../generated/models/settingsDto';
import type { SyncProfileDto } from '../generated/models/syncProfileDto';
import type { ThemeSettingsDto } from '../generated/models/themeSettingsDto';

function themesFromDto(themes: ThemeSettingsDto | undefined): ThemeSettings {
  return {
    activeCustomId: themes?.activeCustomId ?? null,
    custom: (themes?.custom ?? []).map(({ id, name, basedOn, colours, syntax, terminal }) => ({
      id,
      name,
      basedOn,
      colours: { ...colours },
      syntax: { ...syntax },
      terminal: {
        foreground: terminal?.foreground ?? '',
        background: terminal?.background ?? '',
        cursor: terminal?.cursor ?? '',
        selection: terminal?.selection ?? '',
        ansi: [...(terminal?.ansi ?? [])],
      },
    })),
  };
}

function themesToDto(themes: ThemeSettings): ThemeSettingsDto {
  return {
    activeCustomId: themes.activeCustomId ?? null,
    custom: themes.custom.map((theme) => ({
      ...theme,
      colours: { ...theme.colours },
      syntax: { ...theme.syntax },
      terminal: { ...theme.terminal, ansi: [...theme.terminal.ansi] },
    })),
  };
}

/** The wire format writes unset options as `null`. */
function imagePresetFromDto({ name, transform }: ImagePresetDto): ImagePreset {
  const { turn, resize, format, color, unaligned, ...rest } = transform;
  return {
    name,
    transform: {
      ...rest,
      ...(turn == null ? {} : { turn }),
      ...(resize == null ? {} : { resize }),
      ...(format == null ? {} : { format }),
      ...(color == null ? {} : { color }),
      ...(unaligned == null ? {} : { unaligned }),
    },
  };
}

export function settingsFromDto(settings: SettingsDto): Settings {
  return {
    ...settings,
    themes: themesFromDto(settings.themes),
    imagePresets: (settings.imagePresets ?? []).map(imagePresetFromDto),
    semanticMaxSourceMib: settings.semanticMaxSourceMib ?? 64,
    semanticThemeRootIds: settings.semanticThemeRootIds ?? [],
    multiRenamePresets: settings.multiRenamePresets.map((preset) => ({
      ...preset,
      rules: { ...preset.rules, sequence: { ...preset.rules.sequence } },
    })),
    filterPresets: (settings.filterPresets ?? []).map((preset) => ({
      ...preset,
      criteria: filterCriteriaFromDto(preset.criteria),
    })),
    syncProfiles: (settings.syncProfiles ?? []).map(syncProfileFromDto),
    savedSearches: settings.savedSearches.map((saved) => ({
      ...saved,
      query: searchQueryFromDto(saved.query),
    })),
    favouriteLocations: settings.favouriteLocations.map((favourite) => ({
      ...favourite,
      location: { ...favourite.location },
    })),
    recentLocationsByWorkspace: Object.fromEntries(
      Object.entries(settings.recentLocationsByWorkspace).map(([workspaceId, locations]) => [
        workspaceId,
        Array.isArray(locations)
          ? locations.map(
              (location): FileLocation => ({
                providerId: String((location as { providerId?: unknown }).providerId),
                uri: String((location as { uri?: unknown }).uri),
              }),
            )
          : [],
      ]),
    ),
    terminalCommand: settings.terminalCommand ?? null,
    terminalApps: (settings.terminalApps ?? []).map((app) => ({
      name: app.name,
      command: app.command,
    })),
    fileTemplates: (settings.fileTemplates ?? []).map((template) => ({
      ...template,
      openInEditor: template.openInEditor ?? true,
    })),
    templateFolder: settings.templateFolder ?? null,
    editorCommand: settings.editorCommand ?? null,
    rememberFolderViews: settings.rememberFolderViews ?? true,
    checkForBetaUpdates: settings.checkForBetaUpdates ?? false,
    quickFilterMatchMode: settings.quickFilterMatchMode ?? DEFAULT_QUICK_FILTER_MATCH_MODE,
    terminalShellIntegration: settings.terminalShellIntegration ?? 'unset',
    terminalAssistant: settings.terminalAssistant ?? true,
    terminalScrollback: settings.terminalScrollback ?? 10_000,
    editorMaxFileMb: settings.editorMaxFileMb ?? 20,
    diffMaxFileMb: settings.diffMaxFileMb ?? 200,
    editorAutoCloseBrackets: settings.editorAutoCloseBrackets ?? true,
    editorShowWhitespace: settings.editorShowWhitespace ?? false,
    editorAutocomplete: settings.editorAutocomplete ?? true,
    terminalFollowPane: settings.terminalFollowPane ?? true,
    terminalAutoRunReadOnly: settings.terminalAutoRunReadOnly ?? true,
    terminalAllowFileWrites: settings.terminalAllowFileWrites ?? true,
    assistantWebAccess: settings.assistantWebAccess ?? true,
    assistantSessionMemory: settings.assistantSessionMemory ?? false,
    agentFrictionStats: settings.agentFrictionStats ?? true,
    agentLessons: settings.agentLessons ?? false,
    agentLessonsAutoActivate: settings.agentLessonsAutoActivate ?? false,
    terminalHideFunctionKeys: settings.terminalHideFunctionKeys ?? true,
    springLoadDelayMs: settings.springLoadDelayMs ?? 700,
    showFunctionKeys: settings.showFunctionKeys ?? true,
    networkDiscoveryEnabled: settings.networkDiscoveryEnabled ?? false,
    mcpServers: (settings.mcpServers ?? []).map(mcpServerFromDto),
    mcpToolSearchThreshold: settings.mcpToolSearchThreshold ?? 40,
    agentPermissions: agentPermissionsFromDto(settings.agentPermissions),
    pictureInfo: settings.pictureInfo ?? DEFAULT_PICTURE_INFO_SETTINGS,
    directoryTree: { ...DEFAULT_DIRECTORY_TREE_SETTINGS, ...settings.directoryTree },
    lightbox: { ...DEFAULT_LIGHTBOX_SETTINGS, ...settings.lightbox },
    documentHub: { ...DEFAULT_DOCUMENT_HUB_SETTINGS, ...settings.documentHub },
    photoTags: {
      labels: (settings.photoTags?.labels ?? []).map((label) => ({ ...label })),
      captionReuseWindowMinutes:
        settings.photoTags?.captionReuseWindowMinutes ??
        DEFAULT_PHOTO_TAG_SETTINGS.captionReuseWindowMinutes,
    },
    map: settings.map ?? DEFAULT_MAP_SETTINGS,
  };
}

/** Mirrors `DEFAULT_MCP_CALL_TIMEOUT_SECS` in `fm-settings`. */
export const DEFAULT_MCP_CALL_TIMEOUT_SECONDS = 60;

function mcpServerFromDto(server: McpServerSettingsDto): McpServerSettings {
  const secrets = (entries: readonly McpSecretSetting[] | undefined): McpSecretSetting[] =>
    (entries ?? []).map((entry) => ({ ...entry }));
  return {
    name: server.name,
    transport:
      server.transport.kind === 'stdio'
        ? {
            kind: 'stdio',
            command: server.transport.command,
            args: [...(server.transport.args ?? [])],
            env: secrets(server.transport.env),
          }
        : {
            kind: 'http',
            url: server.transport.url,
            headers: secrets(server.transport.headers),
          },
    enabled: server.enabled ?? false,
    trusted: server.trusted ?? false,
    callTimeoutSeconds: server.callTimeoutSeconds ?? DEFAULT_MCP_CALL_TIMEOUT_SECONDS,
  };
}

function mcpServerToDto(server: McpServerSettings): McpServerSettingsDto {
  const { transport } = server;
  return {
    name: server.name,
    transport:
      transport.kind === 'stdio'
        ? {
            kind: 'stdio',
            command: transport.command,
            args: [...transport.args],
            env: transport.env.map((entry) => ({ ...entry })),
          }
        : {
            kind: 'http',
            url: transport.url,
            headers: transport.headers.map((entry) => ({ ...entry })),
          },
    enabled: server.enabled,
    trusted: server.trusted,
    callTimeoutSeconds: server.callTimeoutSeconds,
  };
}

export function searchScopeToDto(scope: SearchQuery['scope']): SearchScopeDto {
  const { locations, excludedFileNames, excludedDirectoryNames, ...flags } = scope;
  return {
    ...flags,
    locations: [...locations],
    ...(excludedFileNames === undefined ? {} : { excludedFileNames: [...excludedFileNames] }),
    ...(excludedDirectoryNames === undefined
      ? {}
      : { excludedDirectoryNames: [...excludedDirectoryNames] }),
  };
}

function searchQueryFromDto(query: SettingsDto['savedSearches'][number]['query']): SearchQuery {
  return {
    schemaVersion: query.schemaVersion === 1 ? 1 : query.schemaVersion === 3 ? 3 : 2,
    mode: query.schemaVersion === 1 && query.content != null ? 'content' : (query.mode ?? 'name'),
    scope: {
      ...query.scope,
      locations: query.scope.locations.map((location) => ({ ...location })),
    },
    ...(query.name == null ? {} : { name: query.name }),
    entryKinds: query.entryKinds ?? [],
    mimeTypes: query.mimeTypes ?? [],
    ...(query.minSizeBytes == null ? {} : { minSizeBytes: query.minSizeBytes }),
    ...(query.maxSizeBytes == null ? {} : { maxSizeBytes: query.maxSizeBytes }),
    ...(query.modifiedAfter == null ? {} : { modifiedAfter: query.modifiedAfter }),
    ...(query.modifiedBefore == null ? {} : { modifiedBefore: query.modifiedBefore }),
    ...(query.content == null ? {} : { content: query.content }),
    ...(query.semantic == null
      ? {}
      : {
          semantic: {
            query: query.semantic.query,
            libraryId: query.semantic.libraryId,
            scope: query.semantic.scope,
            enrolledRootIds: [...(query.semantic.enrolledRootIds ?? [])],
            ...(query.semantic.similarTo == null
              ? {}
              : { similarTo: { ...query.semantic.similarTo } }),
            ...(query.semantic.selectedConcept == null
              ? {}
              : { selectedConcept: { ...query.semantic.selectedConcept } }),
          },
        }),
    ...(query.concept == null
      ? {}
      : {
          concept: {
            ...query.concept,
            enrolledRootIds: [...(query.concept.enrolledRootIds ?? [])],
          },
        }),
    gitStatuses: query.gitStatuses ?? [],
    tags: query.tags ?? [],
    metadata: { ...(query.metadata ?? {}) },
  };
}

function syncProfileFromDto(profile: SyncProfileDto): SyncProfile {
  return {
    ...profile,
    left: { ...profile.left },
    right: { ...profile.right },
    include: [...profile.include],
    exclude: [...profile.exclude],
    schedule: profile.schedule == null ? null : { ...profile.schedule },
    lastRun:
      profile.lastRun == null
        ? null
        : { ...profile.lastRun, message: profile.lastRun.message ?? null },
  };
}

function filterCriteriaFromDto(criteria: FilterCriteriaDto): FilterCriteria {
  return {
    name: criteria.name,
    kind: criteria.kind,
    minSize: criteria.minSize ?? null,
    maxSize: criteria.maxSize ?? null,
    modifiedWithinDays: criteria.modifiedWithinDays ?? null,
    modifiedOlderThanDays: criteria.modifiedOlderThanDays ?? null,
    hidden: criteria.hidden,
    executable: criteria.executable,
  };
}

const AGENT_PERMISSIONS: readonly AgentPermission[] = ['allow', 'ask', 'deny'];

/** The permission settings as the backend sent them; unknown values fall back to asking. */
export function agentPermissionsFromDto(
  dto: AgentPermissionSettingsDto | undefined,
): AgentPermissionSettings {
  if (dto === undefined) return DEFAULT_AGENT_PERMISSIONS;
  return {
    defaultMode:
      dto.defaultMode !== undefined && AGENT_PERMISSION_MODES.includes(dto.defaultMode)
        ? dto.defaultMode
        : DEFAULT_AGENT_PERMISSIONS.defaultMode,
    rules: (dto.rules ?? []).map((rule) => ({
      tool: rule.tool,
      ...(rule.pattern ? { pattern: rule.pattern } : {}),
      permission: AGENT_PERMISSIONS.includes(rule.permission) ? rule.permission : 'ask',
      ...(rule.learned === true ? { learned: true } : {}),
    })),
    allowCommands: dto.allowCommands ?? false,
    sandboxedAuto: dto.sandboxedAuto ?? false,
    runCode: dto.runCode ?? false,
    webSearchUrl: dto.webSearchUrl ?? '',
    ruleSuggestionThreshold:
      dto.ruleSuggestionThreshold ?? DEFAULT_AGENT_PERMISSIONS.ruleSuggestionThreshold,
  };
}

export function settingsToDto({ themes, ...settings }: Settings): SettingsDto {
  return {
    ...settings,
    ...(themes === undefined ? {} : { themes: themesToDto(themes) }),
    defaultColumns: [...settings.defaultColumns],
    defaultStartLocations: [...settings.defaultStartLocations],
    terminalApps: settings.terminalApps.map((app) => ({ ...app })),
    mcpServers: settings.mcpServers.map(mcpServerToDto),
    mcpToolSearchThreshold: settings.mcpToolSearchThreshold,
    agentPermissions: {
      defaultMode: settings.agentPermissions.defaultMode,
      rules: settings.agentPermissions.rules.map((rule) => ({
        tool: rule.tool,
        ...(rule.pattern ? { pattern: rule.pattern } : {}),
        permission: rule.permission,
        ...(rule.learned === true ? { learned: true } : {}),
      })),
      allowCommands: settings.agentPermissions.allowCommands,
      sandboxedAuto: settings.agentPermissions.sandboxedAuto,
      runCode: settings.agentPermissions.runCode,
      webSearchUrl: settings.agentPermissions.webSearchUrl,
      ruleSuggestionThreshold: settings.agentPermissions.ruleSuggestionThreshold,
    },
    fileTemplates: settings.fileTemplates.map((template) => ({ ...template })),
    enabledPlugins: [...settings.enabledPlugins],
    multiRenamePresets: settings.multiRenamePresets.map((preset) => ({
      ...preset,
      rules: { ...preset.rules, sequence: { ...preset.rules.sequence } },
    })),
    filterPresets: settings.filterPresets.map((preset) => ({
      ...preset,
      criteria: { ...preset.criteria },
    })),
    syncProfiles: settings.syncProfiles.map((profile) => ({
      ...profile,
      left: { ...profile.left },
      right: { ...profile.right },
      include: [...profile.include],
      exclude: [...profile.exclude],
      schedule: profile.schedule === null ? null : { ...profile.schedule },
      lastRun: profile.lastRun === null ? null : { ...profile.lastRun },
    })),
    savedSearches: settings.savedSearches.map((saved) => ({
      ...saved,
      query: {
        ...saved.query,
        scope: searchScopeToDto(saved.query.scope),
        entryKinds: [...saved.query.entryKinds],
        mimeTypes: [...saved.query.mimeTypes],
        gitStatuses: [...saved.query.gitStatuses],
        tags: [...saved.query.tags],
        metadata: { ...saved.query.metadata },
        ...(saved.query.semantic === undefined
          ? {}
          : {
              semantic: {
                ...saved.query.semantic,
                enrolledRootIds: [...saved.query.semantic.enrolledRootIds],
              },
            }),
        ...(saved.query.concept === undefined
          ? {}
          : {
              concept: {
                ...saved.query.concept,
                enrolledRootIds: [...saved.query.concept.enrolledRootIds],
              },
            }),
      },
    })),
    favouriteLocations: settings.favouriteLocations.map((favourite) => ({
      ...favourite,
      location: { ...favourite.location },
    })),
    keybindings: { ...settings.keybindings },
    pluginSettings: { ...settings.pluginSettings },
    pictureInfo: {
      ...settings.pictureInfo,
      captionFields: [...settings.pictureInfo.captionFields],
      tooltipFields: [...settings.pictureInfo.tooltipFields],
    },
    directoryTree: {
      allLocations: settings.directoryTree.allLocations,
      expanded: settings.directoryTree.expanded.map(({ root, uris }) => ({
        root,
        uris: [...uris],
      })),
    },
    lightbox: { ...settings.lightbox },
    documentHub: {
      ...settings.documentHub,
      extensions: [...settings.documentHub.extensions],
      basePaths: [...settings.documentHub.basePaths],
      excludedFileNames: [...settings.documentHub.excludedFileNames],
      excludedDirectoryNames: [...settings.documentHub.excludedDirectoryNames],
    },
    photoTags: {
      ...settings.photoTags,
      labels: settings.photoTags.labels.map((label) => ({ ...label })),
    },
    recentLocationsByWorkspace: Object.fromEntries(
      Object.entries(settings.recentLocationsByWorkspace).map(([workspaceId, locations]) => [
        workspaceId,
        locations.map((location) => ({ ...location })),
      ]),
    ),
  };
}
