import m, { type FactoryComponent } from 'mithril';
import { NumberInput, Select, Switch, TextArea, TextInput } from 'mithril-materialized';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { displayShortcut } from '../../app/shell-helpers';
import type { Locale } from '../../i18n';
import { LOCALES, t } from '../../i18n';
import type { en } from '../../i18n/en';
import {
  detectBindingConflicts,
  getLiveBindings,
  type KeybindingRuntime,
} from '../../keybindings/dispatcher';
import type {
  ActionDescriptor,
  Location,
  MapSettings,
  PluginDescriptor,
  PluginId,
  PluginLogEntry,
  SemanticComponentStatus,
  Settings,
  WorkspaceId,
} from '../../models';
import {
  DEFAULT_DOCUMENT_HUB_SETTINGS,
  PHOTO_LABEL_GROUPS,
  type PhotoLabelGroup,
} from '../../models/settings';
import type { ToolbarLayout } from '../../models/toolbar-layout';
import { perfEndAfterRender, perfStart } from '../../utilities/perf';
import { DiagnosticsViewComponent } from '../diagnostics/diagnostics-view';
import {
  CAPTION_FIELD_CHOICES,
  type ImageFieldId,
  TOOLTIP_FIELD_CHOICES,
} from '../directory-table/image-caption';
import { MapSettingsSection } from '../map/map-settings-section';
import { NotesSettingsSection } from '../notes/notes-settings';
import { NAME_SORTING_LOCALES } from '../sorting/sorting';
import { type ToolbarLayoutDraft, ToolbarLayoutEditor } from './toolbar-layout-editor';
import './settings-files.css';
import { tickBox } from '../../components/tick-box';
import { FacesManagement } from '../photos/faces-view';
import { PluginManagement } from '../plugin-management/plugin-management';
import type { SelectionPlatform } from '../selection/keybindings';
import { AgentLessonsPanel } from './agent-lessons-panel';
import { AgentPermissionsEditor } from './agent-permissions-editor';
import { AppUpdateSettings } from './app-update-settings';
import { FileTemplatesEditor } from './file-templates-editor';
import { keybindingGroups } from './keybinding-list';
import { type LlmDiscoveredEndpoint, LlmDiscovery } from './llm-discovery';
import { LlmProfileManagement, type LlmProfileManagementAttrs } from './llm-profile-management';
import { LlmRoleManagement } from './llm-role-management';
import { McpServersEditor } from './mcp-servers-editor';
import { NameIndexSettings } from './name-index-settings';
import {
  SemanticComponentManagement,
  type SemanticComponentManagementAttrs,
} from './semantic-component-management';
import { SemanticLibraryManagement } from './semantic-library-management';
import { SemanticOcrManagement } from './semantic-ocr-management';
import { SemanticVocabularyManagement } from './semantic-vocabulary-management';
import {
  cloneSettings,
  formatListInput,
  formatTerminalApps,
  parseListInput,
  parseTerminalApps,
  setKeybindingOverride,
  validateSettingsDraft,
} from './settings-model';
import { ShellIntegrationSettings } from './shell-integration-settings';
import { ThemeSettings } from './theme-settings';
import { ToolCallingStatus } from './tool-calling-status';
import { WatchedFoldersSettings } from './watched-folders-settings';

/** Every column the directory table can show, in the fixed order the table renders them. */
const PHOTO_GROUP_KEYS = {
  scene: 'groupScene',
  object: 'groupObject',
  event: 'groupEvent',
  documentType: 'groupDocumentType',
  messaging: 'groupMessaging',
  screenshot: 'groupScreenshot',
} as const satisfies Record<PhotoLabelGroup, keyof typeof en.photoAnnotation>;

const AVAILABLE_DEFAULT_COLUMNS = [
  { id: 'core.name', labelKey: 'name' },
  { id: 'core.extension', labelKey: 'ext' },
  { id: 'core.size', labelKey: 'size' },
  { id: 'core.gitStatus', labelKey: 'gitStatus' },
  { id: 'core.modified', labelKey: 'modified' },
] as const satisfies readonly { readonly id: string; readonly labelKey: keyof typeof en.table }[];

/** The parts of "Files & operations", each shown on its own from the inline submenu. */
/** A language's own name ("svenska"), so a person finds it whatever the interface language is. */
function languageName(tag: string): string {
  try {
    return new Intl.DisplayNames([tag], { type: 'language' }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}

export type FilesPart =
  | 'behavior'
  | 'pictures'
  | 'documentHub'
  | 'photoTags'
  | 'watchedFolders'
  | 'nameIndex'
  | 'operations'
  | 'workspaceDefaults'
  | 'terminal'
  | 'notes'
  | 'fileTemplates'
  | 'editor';

export type SettingsSection =
  | 'appearance'
  | 'files'
  | 'map'
  | 'keybindings'
  | 'plugins'
  | 'semantic'
  | 'llm'
  | 'updates'
  | 'diagnostics';

function semanticComponentsInstalled(status: SemanticComponentStatus | undefined): boolean {
  return (
    status?.lifecycle.state === 'installedEnabled' ||
    status?.lifecycle.state === 'paused' ||
    status?.lifecycle.state === 'migrating' ||
    status?.lifecycle.state === 'updateFailedRolledBack'
  );
}

/** A section always starts at its top: the body keeps the scroll position of the section it left. */
function scrollSettingsToTop(event: MouseEvent): void {
  const layout = (event.currentTarget as HTMLElement).closest('.fm-settings-editor-layout');
  const body = layout?.querySelector<HTMLElement>('.fm-settings-editor-body');
  if (body !== null && body !== undefined) body.scrollTop = 0;
}

const LANGUAGE_LABEL_KEYS = {
  en: 'languageEnglish',
  nl: 'languageDutch',
  de: 'languageGerman',
  fr: 'languageFrench',
  es: 'languageSpanish',
  it: 'languageItalian',
  pt: 'languagePortuguese',
  pl: 'languagePolish',
} as const satisfies Readonly<Record<Locale, keyof typeof en.settings>>;

export interface SettingsEditorAttrs {
  readonly onVocabularyAttached?: () => void;
  readonly client: FileManagerClient;
  readonly settings: Settings;
  readonly initialSection?: SettingsSection;
  readonly openCloudEndpoint?: (() => boolean) | undefined;
  readonly actions: readonly ActionDescriptor[];
  readonly platform: SelectionPlatform;
  readonly runtime: KeybindingRuntime;
  readonly plugins: readonly PluginDescriptor[];
  readonly activeWorkspaceId?: WorkspaceId;
  readonly activeLocation?: Location | undefined;
  readonly paneFolderLocations?: { left?: Location; right?: Location };
  /** Opens a folder in the active pane and closes settings. */
  readonly onOpenLocation?: (location: Location) => void;
  /** Called on every draft change so appearance fields can preview live without persisting. */
  readonly onPreview: (draft: Settings) => void;
  /** Told when the toolbar layout is saved from this editor, so the bar updates at once (task 0332). */
  readonly onToolbarLayoutChange?: (layout: ToolbarLayout | undefined) => void;
  /** Actions the toolbar shows inline at the last measured width, so the editor matches the bar. */
  readonly toolbarVisibleCount?: number | undefined;
  /** Every command the toolbar and sidebar can place, including the ones the palette lists. */
  readonly toolbarActions?: readonly ActionDescriptor[];
  readonly onSave: (draft: Settings) => Promise<void>;
  readonly onCancel: () => void;
  readonly onTogglePlugin: (pluginId: PluginId, enabled: boolean) => Promise<void>;
  readonly onRequestPluginLogs: (pluginId: PluginId) => Promise<readonly PluginLogEntry[]>;
  readonly onSemanticStatusChange?: (status: SemanticComponentStatus) => void;
  readonly onSemanticInstallationChange?: SemanticComponentManagementAttrs['onInstallationChange'];
  readonly semanticInstallInProgress?: boolean;
  /** Opens the notes setup dialog (task 0337). */
  readonly onOpenNotesSetup?: () => void;
  /** Opens a note, by its path in the notes folder, in an editor (task 0410). */
  readonly onOpenNote?: ((path: string) => void) | undefined;
  /** Opens the semantic consent for the notes folder (task 0337). */
  readonly onIndexNotes?: (root: Location) => void;
}

function errorMessage(error: unknown, fallback: string): string {
  return error instanceof Error ? error.message : fallback;
}

/**
 * Complete settings editor (task 0083): appearance, file behavior, operations,
 * new-workspace defaults, terminal command, keybindings, and plugins. Draft
 * edits preview live (appearance) but only persist through one `onSave` call
 * on the whole document; `onCancel` discards them.
 */
export const SettingsEditor: FactoryComponent<SettingsEditorAttrs> = () => {
  // Seeded lazily from the first real `view()` call rather than the factory's
  // own vnode argument, since only the former is guaranteed to carry attrs.
  let draft: Settings | undefined;
  /** Toolbar layout edits waiting for Save; they reach the bar only once the settings are saved. */
  let toolbarDraft: ToolbarLayoutDraft | undefined;
  let startLocationsText = '';
  let terminalAppsText = '';
  let hubExtensionsText = '';
  let hubListText = { basePaths: '', excludedFileNames: '', excludedDirectoryNames: '' };
  let saving = false;
  let saveError: string | undefined;
  /**
   * Secrets stored for MCP servers during this dialog (task 0370). When the dialog is cancelled or
   * closed, the ones no saved server uses are deleted, so nothing is left in the credential store.
   */
  const storedMcpSecrets = new Set<string>();
  let activeSection: SettingsSection = 'appearance';
  /** The part of "Files & operations" shown alone, chosen from its inline submenu. */
  let activeFilesPart: FilesPart = 'behavior';
  let keybindingFilter = '';
  let lastInitialSection: SettingsSection | undefined;
  let semanticStatus: SemanticComponentStatus | undefined;
  let semanticOcrEnabled: boolean | undefined;
  let saveLlmProfile: (() => Promise<boolean>) | undefined;
  // Bumped when endpoints change, so the roles section reloads its endpoint status (0322).
  let llmRevision = 0;
  const notifyLlmChanged = (): void => {
    llmRevision += 1;
  };
  // A provider chosen in the roles section opens the endpoint editor above with that preset (0325).
  let llmPresetRequest: LlmProfileManagementAttrs['openPreset'];
  let llmPresetRevision = 0;
  let discoveredEndpoint: LlmDiscoveredEndpoint | undefined;
  let llmConnectionsOpen = true;
  let focusLlmConnection = false;

  function openLlmPreset(presetId: string, deferModelDiscovery = false): void {
    llmConnectionsOpen = true;
    focusLlmConnection = true;
    llmPresetRevision += 1;
    llmPresetRequest = { presetId, revision: llmPresetRevision, deferModelDiscovery };
  }

  function resetDraft(current: SettingsEditorAttrs): void {
    draft = cloneSettings(current.settings);
    startLocationsText = formatListInput(draft.defaultStartLocations);
    terminalAppsText = formatTerminalApps(draft.terminalApps);
    hubExtensionsText = draft.documentHub.extensions.join(' ');
    hubListText = {
      basePaths: draft.documentHub.basePaths.join('\n'),
      excludedFileNames: draft.documentHub.excludedFileNames.join('\n'),
      excludedDirectoryNames: draft.documentHub.excludedDirectoryNames.join('\n'),
    };
    saveError = undefined;
  }

  function toggleColumn(current: SettingsEditorAttrs, columnId: string, enabled: boolean): void {
    if (draft === undefined) return;
    const nextIds = new Set(draft.defaultColumns);
    if (enabled) {
      nextIds.add(columnId);
    } else {
      nextIds.delete(columnId);
    }
    update(current, {
      defaultColumns: AVAILABLE_DEFAULT_COLUMNS.map((column) => column.id).filter((id) =>
        nextIds.has(id),
      ),
    });
  }

  /** A labelled checkbox group editing one picture-field list of the settings draft. */
  function pictureFieldChoices(
    current: SettingsEditorAttrs,
    draft: Settings,
    list: 'captionFields' | 'tooltipFields',
    heading: string,
    choices: readonly ImageFieldId[],
  ): m.Vnode {
    const selected = draft.pictureInfo[list];
    return m('.row', [
      m('.col.s12', m('label', heading)),
      ...choices.map((id) =>
        tickBox({
          className: 'col s6 m4',
          label: t('imageMeta', id),
          checked: selected.includes(id),
          onToggle: (checked: boolean) =>
            update(current, {
              pictureInfo: {
                ...draft.pictureInfo,
                [list]: checked
                  ? choices.filter((choice) => choice === id || selected.includes(choice))
                  : selected.filter((existing) => existing !== id),
              },
            }),
        }),
      ),
    ]);
  }

  function update(current: SettingsEditorAttrs, patch: Partial<Settings>): void {
    if (draft === undefined) return;
    draft = { ...draft, ...patch };
    current.onPreview(draft);
    m.redraw();
  }

  /** Deletes the MCP secrets stored here that no saved server uses; the backend keeps the rest. */
  function discardStoredMcpSecrets(client: FileManagerClient): void {
    for (const secret of storedMcpSecrets) {
      void client.discardMcpSecret(secret).catch(() => false);
    }
    storedMcpSecrets.clear();
  }

  function handleCancel(current: SettingsEditorAttrs): void {
    discardStoredMcpSecrets(current.client);
    resetDraft(current);
    toolbarDraft = undefined;
    current.onCancel();
  }

  /** Persists the staged toolbar layout, or resets it, and tells the shell which layout applies. */
  async function saveToolbarDraft(
    current: SettingsEditorAttrs,
    pending: ToolbarLayoutDraft,
  ): Promise<void> {
    const stored = pending.reset
      ? await current.client.resetToolbarLayout().then(() => undefined)
      : await current.client.saveToolbarLayout(pending.layout);
    toolbarDraft = undefined;
    current.onToolbarLayoutChange?.(stored);
  }

  /**
   * Plugin Management's enable/disable toggle persists directly to the backend (as does the
   * independently versioned semantic-library panel), so it doesn't go through `update()`.
   * Without this, `draft.enabledPlugins` stays whatever it was when the dialog opened, and Save
   * would send that stale snapshot back to the backend, silently re-disabling a plugin the user
   * just enabled (and reverting any icon theme install still in flight for it).
   */
  function handleTogglePlugin(
    current: SettingsEditorAttrs,
    pluginId: PluginId,
    enabled: boolean,
  ): Promise<void> {
    return current.onTogglePlugin(pluginId, enabled).then(() => {
      if (draft === undefined) return;
      const nextEnabled = new Set(draft.enabledPlugins);
      if (enabled) {
        nextEnabled.add(pluginId);
      } else {
        nextEnabled.delete(pluginId);
      }
      draft = { ...draft, enabledPlugins: [...nextEnabled] };
    });
  }

  async function handleSave(current: SettingsEditorAttrs): Promise<void> {
    if (draft === undefined) return;
    saving = true;
    saveError = undefined;
    try {
      if (saveLlmProfile !== undefined && !(await saveLlmProfile())) {
        return;
      }
      await current.onSave(draft);
      if (toolbarDraft !== undefined) await saveToolbarDraft(current, toolbarDraft);
    } catch (error: unknown) {
      saveError = errorMessage(error, t('settings', 'saveFailed'));
    } finally {
      saving = false;
      m.redraw();
    }
  }

  return {
    // Closing the dialog, saved or not: what no saved server uses is not kept.
    onremove: ({ attrs: current }) => discardStoredMcpSecrets(current.client),
    view: ({ attrs: current }) => {
      if (current.openCloudEndpoint?.()) openLlmPreset('openAiCompatible', true);
      if (draft === undefined) {
        resetDraft(current);
      }
      if (current.initialSection !== undefined && current.initialSection !== lastInitialSection) {
        activeSection = current.initialSection;
        lastInitialSection = current.initialSection;
      }
      const activeDraft = draft as Settings;
      const errors = validateSettingsDraft(activeDraft);
      const errorsByField = new Map<string, string>(
        errors.map((error): [string, string] => [error.field, error.message]),
      );
      // exactOptionalPropertyTypes forbids assigning `dataError: string | undefined`
      // directly; spread this instead so the key is omitted entirely when unset.
      function errorAttrs(field: string): { dataError?: string } {
        const message = errorsByField.get(field);
        return message === undefined ? {} : { dataError: message };
      }
      const context = {
        scope: 'table' as const,
        platform: current.platform,
        runtime: current.runtime,
      };
      const liveBindings = getLiveBindings(current.actions, activeDraft.keybindings, context);
      const conflicts = detectBindingConflicts(current.actions, activeDraft.keybindings, context);
      const conflictedActionIds = new Set(conflicts.flatMap((conflict) => conflict.actionIds));
      const sections: ReadonlyArray<{ id: SettingsSection; label: string }> = [
        { id: 'appearance', label: t('settings', 'appearance') },
        { id: 'files', label: t('settings', 'filesAndOperations') },
        { id: 'map', label: t('map', 'sectionTitle') },
        { id: 'keybindings', label: t('settings', 'keybindings') },
        { id: 'plugins', label: t('settings', 'plugins') },
        { id: 'semantic', label: t('settings', 'semantic') },
        { id: 'llm', label: t('settings', 'llm') },
        { id: 'updates', label: t('settings', 'updates') },
        { id: 'diagnostics', label: t('shell', 'diagnostics') },
      ];

      const filesParts: ReadonlyArray<{ id: FilesPart; label: string }> = [
        { id: 'behavior', label: t('settings', 'fileBehavior') },
        { id: 'pictures', label: t('settings', 'pictureInfoSection') },
        { id: 'watchedFolders', label: 'Automatic filing' },
        { id: 'nameIndex', label: t('nameIndex', 'title') },
        { id: 'documentHub', label: t('settings', 'documentHubSection') },
        { id: 'photoTags', label: t('photoAnnotation', 'tagLabelsTitle') },
        { id: 'operations', label: t('settings', 'operations') },
        { id: 'workspaceDefaults', label: t('settings', 'newWorkspaceDefaults') },
        { id: 'terminal', label: t('settings', 'terminal') },
        { id: 'notes', label: t('notes', 'settingsTitle') },
        { id: 'fileTemplates', label: t('settings', 'fileTemplates') },
        { id: 'editor', label: t('settings', 'editor') },
      ];

      return [
        m('.fm-settings-editor-layout', [
          m(
            'nav.fm-settings-section-nav',
            { 'aria-label': t('settings', 'settingsSections') },
            sections.flatMap((section) => [
              m(
                'button.fm-settings-section-button',
                {
                  type: 'button',
                  'aria-current': activeSection === section.id ? 'page' : undefined,
                  onclick: (event: MouseEvent) => {
                    const switchStarted = perfStart();
                    scrollSettingsToTop(event);
                    activeSection = section.id;
                    perfEndAfterRender('settings-section', switchStarted, { section: section.id });
                  },
                },
                section.label,
              ),
              section.id === 'files' && activeSection === 'files'
                ? filesParts.map((part) =>
                    m(
                      'button.fm-settings-section-button.fm-settings-subsection-button',
                      {
                        type: 'button',
                        'aria-current': activeFilesPart === part.id ? 'page' : undefined,
                        onclick: (event: MouseEvent) => {
                          scrollSettingsToTop(event);
                          activeFilesPart = part.id;
                        },
                      },
                      part.label,
                    ),
                  )
                : [],
            ]),
          ),
          m(
            '.fm-settings-editor-body',
            {
              'aria-label': t('settings', 'settingsEditor'),
              'data-section': activeSection,
            },
            [
              activeSection === 'appearance'
                ? [
                    m(
                      '.row',
                      m('h4.fm-settings-section-heading.col.s12', t('settings', 'appearance')),
                    ),
                    m('.row', [
                      m(Select<Locale>, {
                        className: 'col s12',
                        label: t('settings', 'language'),
                        options: LOCALES.map((locale) => ({
                          id: locale,
                          label: t('settings', LANGUAGE_LABEL_KEYS[locale]),
                        })),
                        checkedId: activeDraft.language,
                        onchange: ([value]) =>
                          value !== undefined && update(current, { language: value }),
                      }),
                    ]),
                    m(ThemeSettings, {
                      theme: activeDraft.theme,
                      themes: activeDraft.themes,
                      onChange: (patch) => update(current, patch),
                    }),
                    m('.row', [
                      m(NumberInput, {
                        className: 'col s6',
                        label: t('settings', 'fontSize'),
                        value: activeDraft.fontSize,
                        min: 8,
                        max: 32,
                        oninput: (value: number) => update(current, { fontSize: value }),
                        ...errorAttrs('fontSize'),
                      }),
                      m(NumberInput, {
                        className: 'col s6',
                        label: t('settings', 'rowHeight'),
                        value: activeDraft.rowHeight,
                        min: 16,
                        max: 64,
                        oninput: (value: number) => update(current, { rowHeight: value }),
                        ...errorAttrs('rowHeight'),
                      }),
                    ]),
                    m('.row', [
                      m(Select<Settings['dateFormat']>, {
                        className: 'col s6',
                        label: t('settings', 'dateFormat'),
                        options: [
                          { id: 'short', label: t('settings', 'dateFormatShort') },
                          { id: 'medium', label: t('settings', 'dateFormatMedium') },
                          { id: 'iso', label: t('settings', 'dateFormatIso') },
                        ],
                        checkedId: activeDraft.dateFormat,
                        onchange: ([value]) =>
                          value !== undefined && update(current, { dateFormat: value }),
                      }),
                      m(Select<NonNullable<Settings['nameSorting']>>, {
                        className: 'col s6',
                        label: t('settings', 'nameSorting'),
                        options: [
                          { id: 'interface', label: t('settings', 'nameSortingInterface') },
                          { id: 'binary', label: t('settings', 'nameSortingBinary') },
                          { id: 'locale', label: t('settings', 'nameSortingLocale') },
                        ],
                        checkedId: activeDraft.nameSorting ?? 'interface',
                        onchange: ([value]) =>
                          value !== undefined && update(current, { nameSorting: value }),
                      }),
                      activeDraft.nameSorting === 'locale'
                        ? m(Select<string>, {
                            className: 'col s6',
                            label: t('settings', 'nameSortingLanguage'),
                            options: NAME_SORTING_LOCALES.map((tag) => ({
                              id: tag,
                              label: languageName(tag),
                            })),
                            checkedId: activeDraft.nameSortingLocale || 'sv',
                            onchange: ([value]) =>
                              value !== undefined && update(current, { nameSortingLocale: value }),
                          })
                        : undefined,
                      m(Select<Settings['sizeFormat']>, {
                        className: 'col s6',
                        label: t('settings', 'sizeFormat'),
                        options: [
                          { id: 'binary', label: t('settings', 'sizeFormatBinary') },
                          { id: 'decimal', label: t('settings', 'sizeFormatDecimal') },
                          { id: 'bytes', label: t('settings', 'sizeFormatBytes') },
                        ],
                        checkedId: activeDraft.sizeFormat,
                        onchange: ([value]) =>
                          value !== undefined && update(current, { sizeFormat: value }),
                      }),
                    ]),
                    m('.row', [
                      m(NumberInput, {
                        className: 'col s12',
                        label: t('settings', 'remoteScanListingBudget'),
                        value: activeDraft.remoteScanListingBudget ?? 20000,
                        min: 100,
                        oninput: (value: number) =>
                          update(current, { remoteScanListingBudget: Math.max(100, value || 100) }),
                      }),
                      m('.fm-field-help.col.s12', t('settings', 'remoteScanListingBudgetHelp')),
                    ]),
                    m('.row', [
                      m(NumberInput, {
                        className: 'col s6',
                        label: t('settings', 'thumbnailMaxSource'),
                        value: activeDraft.thumbnailMaxSourceMib ?? 25,
                        min: 1,
                        oninput: (value: number) =>
                          update(current, { thumbnailMaxSourceMib: Math.max(1, value || 1) }),
                      }),
                      m(NumberInput, {
                        className: 'col s6',
                        label: t('settings', 'thumbnailCacheSize'),
                        value: activeDraft.thumbnailCacheMib ?? 1024,
                        min: 16,
                        oninput: (value: number) =>
                          update(current, { thumbnailCacheMib: Math.max(16, value || 16) }),
                      }),
                      m('p.col.s12.helper-text', t('settings', 'thumbnailMaxSourceHelp')),
                      m(
                        'button.btn-flat.col.s12.m4',
                        {
                          type: 'button',
                          onclick: () => void current.client.clearThumbnailCache(),
                        },
                        t('settings', 'thumbnailClearCache'),
                      ),
                    ]),
                    m('.row', [
                      m(Select<NonNullable<Settings['compareCase']>>, {
                        className: 'col s6',
                        label: t('settings', 'compareCase'),
                        options: [
                          { id: 'auto', label: t('settings', 'compareCaseAuto') },
                          { id: 'ignore', label: t('settings', 'compareCaseIgnore') },
                          { id: 'match', label: t('settings', 'compareCaseMatch') },
                        ],
                        checkedId: activeDraft.compareCase ?? 'auto',
                        onchange: ([value]) =>
                          value !== undefined && update(current, { compareCase: value }),
                      }),
                      m(NumberInput, {
                        className: 'col s6',
                        label: t('settings', 'compareTolerance'),
                        value: activeDraft.compareTimestampToleranceSeconds ?? 2,
                        min: 0,
                        oninput: (value: number) =>
                          update(current, {
                            compareTimestampToleranceSeconds: Math.max(0, Math.round(value || 0)),
                          }),
                      }),
                      m(Switch, {
                        className: 'col s12',
                        label: t('settings', 'compareIgnoreHourShift'),
                        checked: activeDraft.compareIgnoreHourShift ?? false,
                        onchange: (checked: boolean) =>
                          update(current, { compareIgnoreHourShift: checked }),
                      }),
                    ]),
                    m('.row', [
                      m(Select<string>, {
                        label: t('settings', 'iconTheme'),
                        options: [
                          { id: 'generic', label: t('settings', 'iconThemeGeneric') },
                          { id: 'native', label: t('settings', 'iconThemeNative') },
                          ...current.plugins
                            .filter(
                              (plugin) =>
                                // Backend DTOs serialize absent Option<T> fields as JSON null, not undefined.
                                plugin.iconTheme != null &&
                                Object.keys(plugin.iconTheme.iconDefinitions).length > 0,
                            )
                            .map((plugin) => ({
                              id: plugin.id,
                              label: plugin.enabled
                                ? plugin.name
                                : `${plugin.name} (plugin disabled)`,
                            })),
                        ],
                        checkedId: activeDraft.iconTheme,
                        onchange: ([value]) =>
                          value !== undefined && update(current, { iconTheme: value }),
                      }),
                    ]),
                    m('.row', [
                      m(Switch, {
                        className: 'col s12 m6',
                        label: t('settings', 'showFunctionKeys'),
                        checked: activeDraft.showFunctionKeys,
                        left: t('settings', 'off'),
                        right: t('settings', 'on'),
                        onchange: (checked: boolean) =>
                          update(current, { showFunctionKeys: checked }),
                      }),
                    ]),
                    m('.row', [
                      m(Switch, {
                        className: 'col s12 m6',
                        label: t('settings', 'networkDiscovery'),
                        checked: activeDraft.networkDiscoveryEnabled,
                        left: t('settings', 'off'),
                        right: t('settings', 'on'),
                        onchange: (checked: boolean) =>
                          update(current, { networkDiscoveryEnabled: checked }),
                      }),
                      m('.fm-field-help.col.s12', t('settings', 'networkDiscoveryHelp')),
                    ]),
                    m('.row', [
                      m(Switch, {
                        className: 'col s12 m6',
                        label: t('settings', 'toolbarLayout'),
                        checked: activeDraft.compactToolbar,
                        left: t('settings', 'toolbarFull'),
                        right: t('settings', 'toolbarCompact'),
                        onchange: (checked: boolean) =>
                          update(current, { compactToolbar: checked }),
                      }),
                    ]),
                    m('.row', [
                      m(ToolbarLayoutEditor, {
                        client: current.client,
                        actions: current.toolbarActions ?? current.actions,
                        favourites: current.settings.favouriteLocations,
                        compact: current.settings.compactToolbar,
                        visibleCount: current.toolbarVisibleCount,
                        onDraftChange: (next: ToolbarLayoutDraft) => {
                          toolbarDraft = next;
                        },
                      }),
                    ]),
                  ]
                : undefined,

              activeSection === 'files'
                ? [
                    activeFilesPart === 'behavior'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('settings', 'fileBehavior'),
                            ),
                          ),
                          m('.row', [
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'showHiddenFiles'),
                              checked: activeDraft.showHiddenFiles,
                              left: t('settings', 'hiddenFilesHidden'),
                              right: t('settings', 'hiddenFilesShown'),
                              onchange: (checked: boolean) =>
                                update(current, { showHiddenFiles: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'useSystemFfmpeg'),
                              checked: activeDraft.useSystemFfmpeg === true,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { useSystemFfmpeg: checked }),
                            }),
                            m('p.col.s12', t('settings', 'useSystemFfmpegHint')),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'confirmPermanentDelete'),
                              checked: activeDraft.confirmPermanentDelete,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { confirmPermanentDelete: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'confirmFileOperations'),
                              checked: activeDraft.confirmFileOperations,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { confirmFileOperations: checked }),
                            }),
                            m(NumberInput, {
                              className: 'col s12 m6',
                              label: t('settings', 'springLoadDelay'),
                              value: activeDraft.springLoadDelayMs,
                              min: 0,
                              max: 5000,
                              oninput: (value: number) =>
                                update(current, { springLoadDelayMs: value }),
                              ...errorAttrs('springLoadDelayMs'),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'keepSidecarsWithPhotos'),
                              checked: activeDraft.keepSidecarsWithPhotos,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { keepSidecarsWithPhotos: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'viewerInSeparateWindow'),
                              checked: activeDraft.viewerInSeparateWindow,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { viewerInSeparateWindow: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'rememberFolderViews'),
                              checked: activeDraft.rememberFolderViews,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { rememberFolderViews: checked }),
                            }),
                          ]),
                        ]
                      : undefined,
                    activeFilesPart === 'photoTags'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('photoAnnotation', 'tagLabelsTitle'),
                            ),
                          ),
                          m(
                            '.row',
                            m('p.col.s12.helper-text', t('photoAnnotation', 'tagLabelsIntro')),
                          ),
                          m('.row', [
                            m(NumberInput, {
                              className: 'col s12 m6',
                              label: t('photoAnnotation', 'tagReuseWindow'),
                              value: activeDraft.photoTags.captionReuseWindowMinutes,
                              min: 0,
                              max: 10080,
                              oninput: (value: number) =>
                                update(current, {
                                  photoTags: {
                                    ...activeDraft.photoTags,
                                    captionReuseWindowMinutes: value,
                                  },
                                }),
                            }),
                          ]),
                          activeDraft.photoTags.labels.map((label, index) =>
                            m('.row.fm-photo-label-row', { key: index }, [
                              m(TextInput, {
                                className: 'col s12 m6',
                                label: t('photoAnnotation', 'tagLabelText'),
                                value: label.text,
                                oninput: (text: string) =>
                                  update(current, {
                                    photoTags: {
                                      ...activeDraft.photoTags,
                                      labels: activeDraft.photoTags.labels.map((item, at) =>
                                        at === index ? { ...item, text } : item,
                                      ),
                                    },
                                  }),
                              }),
                              m(Select<PhotoLabelGroup>, {
                                className: 'col s8 m4',
                                label: t('photoAnnotation', 'tagLabelGroup'),
                                options: PHOTO_LABEL_GROUPS.map((id) => ({
                                  id,
                                  label: t('photoAnnotation', PHOTO_GROUP_KEYS[id]),
                                })),
                                checkedId: label.group,
                                onchange: ([group]) =>
                                  group !== undefined &&
                                  update(current, {
                                    photoTags: {
                                      ...activeDraft.photoTags,
                                      labels: activeDraft.photoTags.labels.map((item, at) =>
                                        at === index ? { ...item, group } : item,
                                      ),
                                    },
                                  }),
                              }),
                              m(
                                'button.btn-flat.col.s4.m2',
                                {
                                  type: 'button',
                                  onclick: () =>
                                    update(current, {
                                      photoTags: {
                                        ...activeDraft.photoTags,
                                        labels: activeDraft.photoTags.labels.filter(
                                          (_, at) => at !== index,
                                        ),
                                      },
                                    }),
                                },
                                t('photoAnnotation', 'tagLabelRemove'),
                              ),
                            ]),
                          ),
                          m(
                            '.row',
                            m(
                              '.col.s12',
                              m(
                                'button.btn-flat.fm-photo-label-add',
                                {
                                  type: 'button',
                                  onclick: () =>
                                    update(current, {
                                      photoTags: {
                                        ...activeDraft.photoTags,
                                        labels: [
                                          ...activeDraft.photoTags.labels,
                                          { text: '', group: 'scene' },
                                        ],
                                      },
                                    }),
                                },
                                t('photoAnnotation', 'tagLabelAdd'),
                              ),
                            ),
                          ),
                        ]
                      : undefined,
                    activeFilesPart === 'pictures'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('settings', 'pictureInfoSection'),
                            ),
                          ),
                          m('.row', [
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'pictureTooltip'),
                              checked: activeDraft.pictureInfo.tooltipEnabled,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, {
                                  pictureInfo: {
                                    ...activeDraft.pictureInfo,
                                    tooltipEnabled: checked,
                                  },
                                }),
                            }),
                            m(NumberInput, {
                              className: 'col s12 m6',
                              label: t('settings', 'pictureTooltipDelay'),
                              value: activeDraft.pictureInfo.tooltipDelayMs,
                              min: 0,
                              max: 5000,
                              oninput: (value: number) =>
                                update(current, {
                                  pictureInfo: {
                                    ...activeDraft.pictureInfo,
                                    tooltipDelayMs: value,
                                  },
                                }),
                              ...errorAttrs('tooltipDelayMs'),
                            }),
                          ]),
                          pictureFieldChoices(
                            current,
                            activeDraft,
                            'captionFields',
                            t('settings', 'pictureCaptionFields'),
                            CAPTION_FIELD_CHOICES,
                          ),
                          pictureFieldChoices(
                            current,
                            activeDraft,
                            'tooltipFields',
                            t('settings', 'pictureTooltipFields'),
                            TOOLTIP_FIELD_CHOICES,
                          ),
                        ]
                      : undefined,
                    activeFilesPart === 'watchedFolders'
                      ? m(WatchedFoldersSettings, {
                          client: current.client,
                          paneFolders: current.paneFolderLocations ?? {},
                        })
                      : undefined,
                    activeFilesPart === 'nameIndex'
                      ? m(NameIndexSettings, {
                          client: current.client,
                          paneFolders: current.paneFolderLocations ?? {},
                        })
                      : undefined,
                    activeFilesPart === 'documentHub'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('settings', 'documentHubSection'),
                            ),
                          ),
                          m('.row', m('p.col.s12.helper-text', t('settings', 'documentHubIntro'))),
                          m('.row', [
                            m(TextInput, {
                              className: 'col s12',
                              label: t('settings', 'documentHubExtensions'),
                              helperText: t('settings', 'documentHubExtensionsHint'),
                              value: hubExtensionsText,
                              oninput: (value: string) => {
                                hubExtensionsText = value;
                                update(current, {
                                  documentHub: {
                                    ...activeDraft.documentHub,
                                    extensions: value
                                      .split(/[\s,]+/u)
                                      .filter((item) => item.length > 0),
                                  },
                                });
                              },
                            }),
                          ]),
                          m(
                            '.row',
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'documentHubShowHidden'),
                              checked: activeDraft.documentHub.showHidden,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (showHidden: boolean) =>
                                update(current, {
                                  documentHub: { ...activeDraft.documentHub, showHidden },
                                }),
                            }),
                          ),
                          (
                            ['basePaths', 'excludedFileNames', 'excludedDirectoryNames'] as const
                          ).map((field) =>
                            m(
                              '.row.fm-document-hub-list-field',
                              m(TextArea, {
                                className: 'col s12',
                                label: t(
                                  'settings',
                                  field === 'basePaths'
                                    ? 'documentHubBasePath'
                                    : field === 'excludedFileNames'
                                      ? 'documentHubExcludedFiles'
                                      : 'documentHubExcludedFolders',
                                ),
                                helperText: t(
                                  'settings',
                                  field === 'basePaths'
                                    ? 'documentHubBasePathHint'
                                    : 'documentHubExclusionsHint',
                                ),
                                value: hubListText[field],
                                oninput: (value: string) => {
                                  hubListText[field] = value;
                                  update(current, {
                                    documentHub: {
                                      ...activeDraft.documentHub,
                                      [field]: value
                                        .split(/\r?\n/u)
                                        .map((name) => name.trim())
                                        .filter(Boolean),
                                    },
                                  });
                                },
                              }),
                            ),
                          ),
                          m(
                            '.row',
                            m(
                              '.col.s12.right-align',
                              m(
                                'button.btn-flat',
                                {
                                  type: 'button',
                                  onclick: () => {
                                    hubListText = {
                                      basePaths: DEFAULT_DOCUMENT_HUB_SETTINGS.basePaths.join('\n'),
                                      excludedFileNames:
                                        DEFAULT_DOCUMENT_HUB_SETTINGS.excludedFileNames.join('\n'),
                                      excludedDirectoryNames:
                                        DEFAULT_DOCUMENT_HUB_SETTINGS.excludedDirectoryNames.join(
                                          '\n',
                                        ),
                                    };
                                    hubExtensionsText =
                                      DEFAULT_DOCUMENT_HUB_SETTINGS.extensions.join(' ');
                                    update(current, { documentHub: DEFAULT_DOCUMENT_HUB_SETTINGS });
                                  },
                                },
                                t('settings', 'documentHubReset'),
                              ),
                            ),
                          ),
                        ]
                      : undefined,
                    activeFilesPart === 'operations'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('settings', 'operations'),
                            ),
                          ),
                          m('.row', [
                            m(Select<Settings['defaultConflictPolicy']>, {
                              className: 'col s6',
                              label: t('settings', 'defaultConflictPolicy'),
                              options: [
                                { id: 'ask', label: t('settings', 'conflictAsk') },
                                { id: 'overwrite', label: t('settings', 'conflictOverwrite') },
                                { id: 'keepBoth', label: t('settings', 'conflictKeepBoth') },
                                {
                                  id: 'overwriteOlder',
                                  label: t('settings', 'conflictOverwriteOlder'),
                                },
                                {
                                  id: 'overwriteIfSizeDiffers',
                                  label: t('settings', 'conflictOverwriteIfSizeDiffers'),
                                },
                                { id: 'skip', label: t('settings', 'conflictSkip') },
                              ],
                              checkedId: activeDraft.defaultConflictPolicy,
                              onchange: ([value]) =>
                                value !== undefined &&
                                update(current, { defaultConflictPolicy: value }),
                            }),
                            m(NumberInput, {
                              className: 'col s6',
                              label: t('settings', 'operationConcurrency'),
                              value: activeDraft.operationConcurrency,
                              min: 1,
                              oninput: (value: number) =>
                                update(current, { operationConcurrency: value }),
                              ...errorAttrs('operationConcurrency'),
                            }),
                          ]),
                        ]
                      : undefined,
                    activeFilesPart === 'workspaceDefaults'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('settings', 'newWorkspaceDefaults'),
                            ),
                          ),
                          m('.row', [
                            m(Select<Settings['defaultPaneLayout']>, {
                              label: t('settings', 'defaultPaneLayout'),
                              options: [
                                { id: 'dual', label: t('settings', 'paneLayoutDual') },
                                { id: 'single', label: t('settings', 'paneLayoutSingle') },
                              ],
                              checkedId: activeDraft.defaultPaneLayout,
                              onchange: ([value]) =>
                                value !== undefined &&
                                update(current, { defaultPaneLayout: value }),
                            }),
                          ]),
                          m('.row', [
                            m('fieldset.fm-settings-column-select.col.s12', [
                              m('legend', t('settings', 'defaultColumns')),
                              m(
                                'ul.fm-settings-column-list',
                                AVAILABLE_DEFAULT_COLUMNS.map((column) =>
                                  m('li', [
                                    tickBox({
                                      checked: activeDraft.defaultColumns.includes(column.id),
                                      onToggle: (checked) =>
                                        toggleColumn(current, column.id, checked),
                                      label: t('table', column.labelKey),
                                    }),
                                  ]),
                                ),
                              ),
                            ]),
                          ]),
                          m('.row', [
                            m(TextInput, {
                              label: t('settings', 'defaultStartLocations'),
                              value: startLocationsText,
                              oninput: (value: string) => {
                                startLocationsText = value;
                              },
                              onchange: (value: string) => {
                                startLocationsText = value;
                                update(current, { defaultStartLocations: parseListInput(value) });
                              },
                            }),
                          ]),
                        ]
                      : undefined,
                    activeFilesPart === 'terminal'
                      ? [
                          m(
                            '.row',
                            m('h4.fm-settings-section-heading.col.s12', t('settings', 'terminal')),
                          ),
                          m('.row', [
                            m(TextInput, {
                              label: t('settings', 'terminalCommand'),
                              value: activeDraft.terminalCommand ?? '',
                              placeholder: t('settings', 'systemDefault'),
                              oninput: (value: string) =>
                                update(current, {
                                  terminalCommand: value.trim().length === 0 ? null : value,
                                }),
                              onchange: (value: string) =>
                                update(current, {
                                  terminalCommand: value.trim().length === 0 ? null : value,
                                }),
                            }),
                          ]),

                          m('.row', [
                            m(NumberInput, {
                              className: 'col s12 m6',
                              label: t('settings', 'terminalScrollback'),
                              value: activeDraft.terminalScrollback,
                              min: 100,
                              max: 200_000,
                              step: 1000,
                              onchange: (value: number) => {
                                if (Number.isInteger(value) && value >= 100 && value <= 200_000)
                                  update(current, { terminalScrollback: value });
                              },
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'terminalAssistant'),
                              checked: activeDraft.terminalAssistant,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { terminalAssistant: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'terminalFollowPane'),
                              checked: activeDraft.terminalFollowPane,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { terminalFollowPane: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'terminalAutoRunReadOnly'),
                              checked: activeDraft.terminalAutoRunReadOnly,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { terminalAutoRunReadOnly: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'terminalAllowFileWrites'),
                              checked: activeDraft.terminalAllowFileWrites,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { terminalAllowFileWrites: checked }),
                            }),
                            // Reading is low-risk: no prompt per page, each read is a step line (0363).
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'assistantWebAccess'),
                              checked: activeDraft.assistantWebAccess,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { assistantWebAccess: checked }),
                            }),
                            // Session summaries become notes in sessions/ of the notes folder (0358).
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'assistantSessionMemory'),
                              checked: activeDraft.assistantSessionMemory,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { assistantSessionMemory: checked }),
                            }),
                            // Content-free counts per tool and model, kept on this device (0408).
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'agentFrictionStats'),
                              checked: activeDraft.agentFrictionStats,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { agentFrictionStats: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'terminalHideFunctionKeys'),
                              checked: activeDraft.terminalHideFunctionKeys,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { terminalHideFunctionKeys: checked }),
                            }),
                          ]),

                          m(ToolCallingStatus, { client: current.client }),

                          m(McpServersEditor, {
                            client: current.client,
                            servers: activeDraft.mcpServers,
                            toolSearchThreshold: activeDraft.mcpToolSearchThreshold,
                            onToolSearchThresholdChange: (mcpToolSearchThreshold: number) =>
                              update(current, { mcpToolSearchThreshold }),
                            onChange: (mcpServers: Settings['mcpServers']) =>
                              update(current, { mcpServers }),
                            onSecretStored: (secret: string) => storedMcpSecrets.add(secret),
                          }),

                          m(AgentPermissionsEditor, {
                            permissions: activeDraft.agentPermissions,
                            onChange: (agentPermissions: Settings['agentPermissions']) =>
                              update(current, { agentPermissions }),
                          }),

                          m(AgentLessonsPanel, {
                            client: current.client,
                            learn: activeDraft.agentLessons,
                            autoActivate: activeDraft.agentLessonsAutoActivate,
                            onLearnChange: (agentLessons: boolean) =>
                              update(current, { agentLessons }),
                            onAutoActivateChange: (agentLessonsAutoActivate: boolean) =>
                              update(current, { agentLessonsAutoActivate }),
                            onEdit: current.onOpenNote,
                          }),

                          m('.row', [
                            m('.col.s12.fm-settings-terminal-apps', [
                              m(
                                'label',
                                { for: 'settings-terminal-apps' },
                                t('settings', 'terminalApps'),
                              ),
                              m('textarea#settings-terminal-apps.browser-default', {
                                rows: 5,
                                spellcheck: false,
                                value: terminalAppsText,
                                oninput: (event: InputEvent) => {
                                  terminalAppsText = (event.currentTarget as HTMLTextAreaElement)
                                    .value;
                                  update(current, {
                                    terminalApps: parseTerminalApps(terminalAppsText),
                                  });
                                },
                              }),
                              m('p.helper-text', t('settings', 'terminalAppsHelp')),
                            ]),
                          ]),
                        ]
                      : undefined,
                    activeFilesPart === 'notes'
                      ? [
                          current.onOpenNotesSetup === undefined
                            ? undefined
                            : m(NotesSettingsSection, {
                                client: current.client,
                                desktop: current.runtime === 'desktop',
                                onChangeFolder: current.onOpenNotesSetup,
                                onIndexFolder: current.onIndexNotes,
                              }),
                        ]
                      : undefined,
                    activeFilesPart === 'fileTemplates'
                      ? [
                          m(
                            '.row',
                            m(
                              'h4.fm-settings-section-heading.col.s12',
                              t('settings', 'fileTemplates'),
                            ),
                          ),
                          m('.row', [
                            m('.col.s12', [
                              m(FileTemplatesEditor, {
                                templates: activeDraft.fileTemplates,
                                onChange: (fileTemplates) => update(current, { fileTemplates }),
                                folder: activeDraft.templateFolder,
                                onFolderChange: (templateFolder) =>
                                  update(current, { templateFolder }),
                              }),
                              m('p.helper-text', t('settings', 'fileTemplatesHelp')),
                            ]),
                          ]),
                        ]
                      : undefined,
                    activeFilesPart === 'editor'
                      ? [
                          m(
                            '.row',
                            m('h4.fm-settings-section-heading.col.s12', t('settings', 'editor')),
                          ),
                          m('.row', [
                            m(TextInput, {
                              label: t('settings', 'editorCommand'),
                              value: activeDraft.editorCommand ?? '',
                              placeholder: t('settings', 'systemDefault'),
                              oninput: (value: string) =>
                                update(current, {
                                  editorCommand: value.trim().length === 0 ? null : value,
                                }),
                              onchange: (value: string) =>
                                update(current, {
                                  editorCommand: value.trim().length === 0 ? null : value,
                                }),
                            }),
                          ]),
                          m('.row', [
                            m(NumberInput, {
                              className: 'col s12 m6',
                              label: t('settings', 'editorMaxFileMb'),
                              value: activeDraft.editorMaxFileMb,
                              min: 1,
                              max: 64,
                              onchange: (value: number) => {
                                if (Number.isInteger(value) && value >= 1 && value <= 64)
                                  update(current, { editorMaxFileMb: value });
                              },
                            }),
                            m(NumberInput, {
                              className: 'col s12 m6',
                              label: t('settings', 'diffMaxFileMb'),
                              value: activeDraft.diffMaxFileMb,
                              min: 2,
                              max: 4096,
                              onchange: (value: number) => {
                                if (Number.isInteger(value) && value >= 2 && value <= 4096)
                                  update(current, { diffMaxFileMb: value });
                              },
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'editorAutoCloseBrackets'),
                              checked: activeDraft.editorAutoCloseBrackets,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { editorAutoCloseBrackets: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'editorShowWhitespace'),
                              checked: activeDraft.editorShowWhitespace,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { editorShowWhitespace: checked }),
                            }),
                            m(Switch, {
                              className: 'col s12 m6',
                              label: t('settings', 'editorAutocomplete'),
                              checked: activeDraft.editorAutocomplete,
                              left: t('settings', 'off'),
                              right: t('settings', 'on'),
                              onchange: (checked: boolean) =>
                                update(current, { editorAutocomplete: checked }),
                            }),
                          ]),
                        ]
                      : undefined,
                  ]
                : undefined,

              activeSection === 'map'
                ? m(MapSettingsSection, {
                    client: current.client,
                    settings: activeDraft.map,
                    onChange: (map: MapSettings) => update(current, { map }),
                  })
                : undefined,

              activeSection === 'keybindings'
                ? [
                    m(
                      '.row',
                      m('h4.fm-settings-section-heading.col.s12', t('settings', 'keybindings')),
                    ),
                    conflicts.length === 0
                      ? undefined
                      : m(
                          'ul.fm-settings-keybinding-conflicts',
                          { role: 'alert' },
                          conflicts.map((conflict) =>
                            m(
                              'li',
                              t('settings', 'keybindingConflict', {
                                shortcut: displayShortcut(conflict.shortcut, current.platform),
                                actions: conflict.actionIds.join(', '),
                              }),
                            ),
                          ),
                        ),
                    m(TextInput, {
                      className: 'fm-settings-keybinding-filter',
                      label: t('settings', 'keybindingFilter'),
                      value: keybindingFilter,
                      oninput: (value: string) => {
                        keybindingFilter = value;
                      },
                    }),
                    keybindingGroups(
                      current.actions,
                      liveBindings,
                      activeDraft.keybindings,
                      current.platform,
                      keybindingFilter,
                    ).map((group) =>
                      m(
                        'section.fm-settings-keybinding-group',
                        { key: group.category, 'aria-label': group.label },
                        [
                          m('h5.fm-settings-keybinding-group-title', group.label),
                          m(
                            'ul.fm-settings-keybindings.row',
                            group.rows.map(({ action, title }) => {
                              const shortcut = liveBindings.find(
                                (binding) => binding.actionId === action.id,
                              );
                              return m(
                                'li.fm-settings-keybinding-row.col.s12.m6',
                                {
                                  key: action.id,
                                  'data-action-id': action.id,
                                  'data-conflict': String(conflictedActionIds.has(action.id)),
                                },
                                [
                                  m('span.fm-settings-keybinding-title', title),
                                  m(TextInput, {
                                    className: 'fm-settings-keybinding-input',
                                    value: activeDraft.keybindings[action.id] ?? '',
                                    placeholder:
                                      shortcut === undefined
                                        ? t('settings', 'shortcutNone')
                                        : displayShortcut(shortcut.shortcut, current.platform),
                                    oninput: (value: string) =>
                                      update(current, {
                                        keybindings: setKeybindingOverride(
                                          activeDraft.keybindings,
                                          action.id,
                                          value,
                                        ),
                                      }),
                                    onchange: (value: string) =>
                                      update(current, {
                                        keybindings: setKeybindingOverride(
                                          activeDraft.keybindings,
                                          action.id,
                                          value,
                                        ),
                                      }),
                                  }),
                                  shortcut?.available === false
                                    ? m(
                                        'span.fm-settings-keybinding-unavailable',
                                        t('settings', 'unavailableInBrowser'),
                                      )
                                    : undefined,
                                ],
                              );
                            }),
                          ),
                        ],
                      ),
                    ),
                  ]
                : undefined,

              m('.fm-settings-section-content', { hidden: activeSection !== 'semantic' }, [
                m(
                  '.row',
                  m('h4.fm-settings-section-heading.col.s12', t('semanticComponents', 'title')),
                ),
                m(
                  '.row',
                  m(SemanticComponentManagement, {
                    client: current.client,
                    ...(current.onSemanticInstallationChange === undefined
                      ? {}
                      : { onInstallationChange: current.onSemanticInstallationChange }),
                    ...(current.semanticInstallInProgress === undefined
                      ? {}
                      : { installInProgress: current.semanticInstallInProgress }),
                    onStatusChange: (status) => {
                      semanticStatus = status;
                      current.onSemanticStatusChange?.(status);
                      m.redraw();
                    },
                  }),
                ),
                semanticComponentsInstalled(semanticStatus)
                  ? [
                      m(
                        '.row',
                        m(SemanticLibraryManagement, {
                          client: current.client,
                          ...(current.onOpenLocation === undefined
                            ? {}
                            : { onOpenLocation: current.onOpenLocation }),
                          ...(current.activeWorkspaceId === undefined
                            ? {}
                            : { workspaceId: current.activeWorkspaceId }),
                          ...(current.activeLocation === undefined
                            ? {}
                            : { location: current.activeLocation }),
                        }),
                      ),
                      m('details.fm-settings-semantic-tools', [
                        m('summary', t('semanticLibrary', 'maxFileSize')),
                        m('.row', [
                          m(NumberInput, {
                            className: 'col s6',
                            label: `${t('semanticLibrary', 'maxFileSize')} (${t('semanticLibrary', 'mebibytes')})`,
                            value: activeDraft.semanticMaxSourceMib,
                            min: 0,
                            oninput: (value: number) =>
                              update(current, { semanticMaxSourceMib: Math.max(0, value || 0) }),
                          }),
                          m(
                            'p.col.s12.fm-semantic-library-guidance',
                            t('semanticLibrary', 'maxFileSizeHelp'),
                          ),
                        ]),
                      ]),
                      m('details.fm-settings-semantic-tools', [
                        m(
                          'summary',
                          t(
                            'semanticLibrary',
                            semanticOcrEnabled === undefined
                              ? 'pdfTools'
                              : semanticOcrEnabled
                                ? 'pdfToolsEnabled'
                                : 'pdfToolsDisabled',
                          ),
                        ),
                        m(SemanticOcrManagement, {
                          client: current.client,
                          hideHeading: true,
                          onStatusChange: (status) => {
                            semanticOcrEnabled = status.enabled;
                          },
                        }),
                      ]),
                      m('details.fm-settings-semantic-tools', [
                        m('summary', t('faces', 'title')),
                        m(FacesManagement, { client: current.client }),
                      ]),
                      m('details.fm-settings-semantic-tools', [
                        m('summary', t('semanticVocabulary', 'title')),
                        m(
                          '.row',
                          m(SemanticVocabularyManagement, {
                            client: current.client,
                            ...(current.onVocabularyAttached === undefined
                              ? {}
                              : { onAttached: current.onVocabularyAttached }),
                            ...(current.activeWorkspaceId === undefined
                              ? {}
                              : { workspaceId: current.activeWorkspaceId }),
                          }),
                        ),
                      ]),
                    ]
                  : m('p.fm-settings-semantic-gate', t('settings', 'semanticEnableHint')),
              ]),

              m(
                '.fm-settings-section-content.fm-llm-settings',
                { hidden: activeSection !== 'llm' },
                [
                  activeSection === 'llm'
                    ? m(LlmDiscovery, {
                        client: current.client,
                        onConnectCloud: () => openLlmPreset('openAiCompatible', true),
                        endpointRevision: llmRevision,
                        onConfigured: (endpoint) => {
                          discoveredEndpoint = endpoint;
                          notifyLlmChanged();
                        },
                      })
                    : null,
                  m(
                    'details.fm-llm-connections',
                    {
                      open: llmConnectionsOpen,
                      ontoggle: (event: Event) => {
                        llmConnectionsOpen = (event.currentTarget as HTMLDetailsElement).open;
                      },
                      onupdate: ({ dom }: { dom: Element }) => {
                        if (!focusLlmConnection) return;
                        focusLlmConnection = false;
                        dom.scrollIntoView?.({ block: 'nearest' });
                        dom.querySelector<HTMLElement>('button.select-dropdown')?.focus();
                      },
                    },
                    [
                      m('summary', t('llmProfiles', 'connectionsTitle')),
                      m(LlmProfileManagement, {
                        client: current.client,
                        onSaveHandlerChange: (handler) => {
                          saveLlmProfile = handler;
                        },
                        onChanged: notifyLlmChanged,
                        openPreset: llmPresetRequest,
                        discoveredEndpoint,
                      }),
                    ],
                  ),
                  m('h4.fm-llm-settings-title', t('llmRoles', 'title')),
                  m(LlmRoleManagement, {
                    client: current.client,
                    revision: llmRevision,
                    embeddingModelId: semanticStatus?.activeModel?.identity.modelId,
                    onManageSemantic: () => {
                      activeSection = 'semantic';
                    },
                    onCreateEndpoint: openLlmPreset,
                  }),
                ],
              ),

              activeSection === 'plugins'
                ? [
                    m(
                      '.row',
                      m('h4.fm-settings-section-heading.col.s12', t('settings', 'plugins')),
                    ),
                    m(PluginManagement, {
                      plugins: current.plugins,
                      onToggle: (pluginId, enabled) =>
                        handleTogglePlugin(current, pluginId, enabled),
                      onRequestLogs: current.onRequestPluginLogs,
                    }),
                  ]
                : undefined,

              activeSection === 'updates'
                ? [
                    m(
                      '.row',
                      m('h4.fm-settings-section-heading.col.s12', t('settings', 'updates')),
                    ),
                    m(AppUpdateSettings, {
                      client: current.client,
                      automaticChecks: activeDraft.checkForUpdatesAutomatically,
                      onAutomaticChecksChange: (enabled) =>
                        update(current, { checkForUpdatesAutomatically: enabled }),
                      includeBeta: activeDraft.checkForBetaUpdates,
                      onIncludeBetaChange: (enabled) =>
                        update(current, { checkForBetaUpdates: enabled }),
                    }),
                    m(ShellIntegrationSettings, { client: current.client }),
                  ]
                : undefined,

              activeSection === 'diagnostics'
                ? [
                    m(
                      '.row',
                      m('h4.fm-settings-section-heading.col.s12', t('shell', 'systemDiagnostics')),
                    ),
                    m(DiagnosticsViewComponent, {
                      client: current.client,
                      windowHost: current.client.windowHost,
                      betaUpdates: activeDraft.checkForBetaUpdates,
                    }),
                  ]
                : undefined,

              errors.length === 0
                ? undefined
                : m(
                    'ul.fm-settings-validation-errors',
                    { role: 'alert' },
                    errors.map((error) => m('li', error.message)),
                  ),
              saveError === undefined
                ? undefined
                : m('.fm-settings-save-error', { role: 'alert' }, saveError),
            ],
          ),
        ]),
        m('.fm-settings-editor-actions', [
          m(
            'button.btn-flat.fm-settings-cancel',
            { type: 'button', onclick: () => handleCancel(current) },
            t('button', 'cancel'),
          ),
          m(
            'button.btn-flat.fm-settings-save',
            {
              type: 'button',
              disabled: errors.length > 0 || saving,
              onclick: () => void handleSave(current),
            },
            saving ? t('button', 'saving') : t('button', 'save'),
          ),
        ]),
      ];
    },
  };
};
