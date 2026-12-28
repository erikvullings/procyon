import { t } from '../../i18n';
import type { Settings, TerminalApp } from '../../models';
import { validateMapSettings } from '../map/map-settings';

/** Deep-clones a settings document so drafts never alias the saved copy. */
export function cloneSettings(settings: Settings): Settings {
  return {
    ...settings,
    map: {
      ...settings.map,
      pmtilesLocation:
        settings.map.pmtilesLocation == null ? null : { ...settings.map.pmtilesLocation },
    },
    defaultColumns: [...settings.defaultColumns],
    keybindings: { ...settings.keybindings },
    enabledPlugins: [...settings.enabledPlugins],
    pluginSettings: { ...settings.pluginSettings },
    defaultStartLocations: [...settings.defaultStartLocations],
    terminalApps: settings.terminalApps.map((app) => ({ ...app })),
    fileTemplates: settings.fileTemplates.map((template) => ({ ...template })),
    favouriteLocations: settings.favouriteLocations.map((favourite) => ({
      ...favourite,
      location: { ...favourite.location },
    })),
    recentLocationsByWorkspace: Object.fromEntries(
      Object.entries(settings.recentLocationsByWorkspace).map(([workspaceId, locations]) => [
        workspaceId,
        locations.map((location) => ({ ...location })),
      ]),
    ),
    savedSearches: settings.savedSearches.map((saved) => ({
      ...saved,
      query: {
        ...saved.query,
        scope: {
          ...saved.query.scope,
          locations: saved.query.scope.locations.map((location) => ({ ...location })),
        },
        ...(saved.query.name == null ? {} : { name: { ...saved.query.name } }),
        entryKinds: [...(saved.query.entryKinds ?? [])],
        mimeTypes: [...(saved.query.mimeTypes ?? [])],
        ...(saved.query.content == null ? {} : { content: { ...saved.query.content } }),
        gitStatuses: [...(saved.query.gitStatuses ?? [])],
        tags: [...(saved.query.tags ?? [])],
        metadata: { ...(saved.query.metadata ?? {}) },
      },
    })),
  };
}

/** Structural equality for two settings documents (order-sensitive for lists). */
export function isSettingsEqual(a: Settings, b: Settings): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Parses a comma-separated list editor field into a trimmed, non-empty array. */
export function parseListInput(value: string): readonly string[] {
  return value
    .split(',')
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

/**
 * Parses the terminal-apps editor text: one `Name = command` per line. Lines without a name, a
 * command or the `=` are skipped, so a half-typed line never reaches the backend.
 */
export function parseTerminalApps(value: string): readonly TerminalApp[] {
  return value.split('\n').flatMap((line) => {
    const separator = line.indexOf('=');
    if (separator < 0) return [];
    const name = line.slice(0, separator).trim();
    const command = line.slice(separator + 1).trim();
    return name === '' || command === '' ? [] : [{ name, command }];
  });
}

/** Formats terminal apps back into the `Name = command` lines the editor displays. */
export function formatTerminalApps(apps: readonly TerminalApp[]): string {
  return apps.map((app) => `${app.name} = ${app.command}`).join('\n');
}

/** Formats an array back into the comma-separated text a list editor field displays. */
export function formatListInput(values: readonly string[]): string {
  return values.join(', ');
}

export interface SettingsValidationError {
  readonly field: string;
  readonly message: string;
}

/** Validates the fields the settings editor lets a user type freely. */
export function validateSettingsDraft(draft: Settings): readonly SettingsValidationError[] {
  const errors: SettingsValidationError[] = [];
  if (!Number.isFinite(draft.fontSize) || draft.fontSize < 8 || draft.fontSize > 32) {
    errors.push({ field: 'fontSize', message: t('settings', 'fontSizeRange') });
  }
  if (!Number.isFinite(draft.rowHeight) || draft.rowHeight < 16 || draft.rowHeight > 64) {
    errors.push({ field: 'rowHeight', message: t('settings', 'rowHeightRange') });
  }
  const delay = draft.pictureInfo.tooltipDelayMs;
  if (!Number.isInteger(delay) || delay < 0 || delay > 5_000) {
    errors.push({ field: 'tooltipDelayMs', message: t('settings', 'tooltipDelayRange') });
  }
  const springDelay = draft.springLoadDelayMs;
  if (!Number.isInteger(springDelay) || springDelay < 0 || springDelay > 5_000) {
    errors.push({ field: 'springLoadDelayMs', message: t('settings', 'springLoadDelayRange') });
  }
  const mapProblem = validateMapSettings(draft.map);
  if (mapProblem !== undefined) {
    errors.push({ field: 'map', message: t('map', mapProblem) });
  }
  if (!Number.isInteger(draft.operationConcurrency) || draft.operationConcurrency < 1) {
    errors.push({
      field: 'operationConcurrency',
      message: t('settings', 'operationConcurrencyRange'),
    });
  }
  return errors;
}

/** Sets or clears one action's keybinding override, keeping the map otherwise unchanged. */
export function setKeybindingOverride(
  keybindings: Readonly<Record<string, string>>,
  actionId: string,
  shortcutText: string,
): Record<string, string> {
  const next = { ...keybindings };
  const trimmed = shortcutText.trim();
  if (trimmed.length === 0) {
    delete next[actionId];
  } else {
    next[actionId] = trimmed;
  }
  return next;
}
