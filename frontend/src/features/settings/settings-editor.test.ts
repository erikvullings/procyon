import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { ActionDescriptor, PluginDescriptor, Settings } from '../../models';
import {
  DEFAULT_AGENT_PERMISSIONS,
  DEFAULT_DIRECTORY_TREE_SETTINGS,
  DEFAULT_DOCUMENT_HUB_SETTINGS,
  DEFAULT_LIGHTBOX_SETTINGS,
  DEFAULT_PHOTO_TAG_SETTINGS,
  DEFAULT_PICTURE_INFO_SETTINGS,
} from '../../models/settings';
import { DEFAULT_MAP_SETTINGS } from '../map/map-settings';
import { DEFAULT_FILE_TEMPLATES } from '../templates/file-templates';
import { SettingsEditor } from './settings-editor';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function fixtureSettings(overrides: Partial<Settings> = {}): Settings {
  return {
    semanticMaxSourceMib: 64,
    pictureInfo: DEFAULT_PICTURE_INFO_SETTINGS,
    directoryTree: DEFAULT_DIRECTORY_TREE_SETTINGS,
    lightbox: DEFAULT_LIGHTBOX_SETTINGS,
    documentHub: DEFAULT_DOCUMENT_HUB_SETTINGS,
    photoTags: DEFAULT_PHOTO_TAG_SETTINGS,
    agentPermissions: DEFAULT_AGENT_PERMISSIONS,
    mcpServers: [],
    mcpToolSearchThreshold: 40,
    semanticThemeRootIds: [],
    quickFilterMatchMode: 'fuzzy',
    terminalShellIntegration: 'unset',
    terminalAssistant: true,
    terminalScrollback: 10_000,
    editorMaxFileMb: 20,
    diffMaxFileMb: 200,
    editorAutoCloseBrackets: true,
    editorShowWhitespace: true,
    editorAutocomplete: true,
    terminalFollowPane: true,
    terminalAutoRunReadOnly: true,
    terminalAllowFileWrites: true,
    assistantWebAccess: true,
    assistantSessionMemory: false,
    agentFrictionStats: true,
    agentLessons: false,
    agentLessonsAutoActivate: false,
    terminalHideFunctionKeys: true,
    springLoadDelayMs: 700,
    showFunctionKeys: true,
    networkDiscoveryEnabled: false,
    schemaVersion: 2,
    theme: 'auto',
    language: 'en',
    fontSize: 13,
    rowHeight: 22,
    dateFormat: 'medium',
    sizeFormat: 'binary',
    showHiddenFiles: false,
    compactToolbar: true,
    confirmPermanentDelete: true,
    confirmFileOperations: true,
    keepSidecarsWithPhotos: true,
    defaultConflictPolicy: 'ask',
    operationConcurrency: 2,
    defaultPaneLayout: 'dual',
    defaultColumns: ['core.name', 'core.size'],
    columnWidths: {},
    keybindings: {},
    enabledPlugins: [],
    pluginSettings: {},
    terminalCommand: null,
    terminalApps: [],
    fileTemplates: [],
    templateFolder: null,
    editorCommand: null,
    defaultStartLocations: [],
    favouriteLocations: [],
    recentLocationsByWorkspace: {},
    multiRenamePresets: [],
    filterPresets: [],
    syncProfiles: [],
    savedSearches: [],
    iconTheme: 'generic',
    checkForUpdatesAutomatically: true,
    checkForBetaUpdates: false,
    viewerInSeparateWindow: false,
    rememberFolderViews: true,
    map: DEFAULT_MAP_SETTINGS,
    ...overrides,
  };
}

const actions: readonly ActionDescriptor[] = [
  {
    id: 'core.rename',
    title: 'Rename',
    category: 'fileOperations',
    defaultShortcuts: [{ key: 'F2' }],
    contextRequirements: {},
    source: { kind: 'core' },
  },
  {
    id: 'core.copy',
    title: 'Copy',
    category: 'fileOperations',
    defaultShortcuts: [{ key: 'F5' }],
    contextRequirements: {},
    source: { kind: 'core' },
  },
];

function mountEditor(overrides: Partial<Parameters<typeof SettingsEditor>[0]['attrs']> = {}) {
  const onPreview = vi.fn();
  const onSave = vi.fn().mockResolvedValue(undefined);
  const onCancel = vi.fn();
  const onTogglePlugin = vi.fn();
  const onRequestPluginLogs = vi.fn();
  const client = new MockFileManagerClient();
  m.mount(root, {
    view: () =>
      m(SettingsEditor, {
        settings: fixtureSettings(),
        actions,
        platform: 'windows',
        runtime: 'desktop',
        client,
        plugins: [],
        onPreview,
        onSave,
        onCancel,
        onTogglePlugin,
        onRequestPluginLogs,
        ...overrides,
      }),
  });
  m.redraw.sync();
  return { client, onPreview, onSave, onCancel, onTogglePlugin, onRequestPluginLogs };
}

function numberInput(label: string): HTMLInputElement {
  const input = [...root.querySelectorAll('input')].find(
    (candidate) => candidate.closest('.input-field')?.querySelector('label')?.textContent === label,
  );
  if (!(input instanceof HTMLInputElement)) throw new Error(`no number input labeled ${label}`);
  return input;
}

function fireChange(input: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  m.redraw.sync();
}

function openSection(label: string): void {
  const button = [...root.querySelectorAll<HTMLButtonElement>('.fm-settings-section-button')].find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  if (button === undefined) throw new Error(`no settings section labelled ${label}`);
  button.click();
  m.redraw.sync();
}

describe('SettingsEditor', () => {
  it('starts AI setup with open connections before model assignments', async () => {
    mountEditor();
    openSection('LLM (AI)');
    await vi.waitFor(() => expect(root.querySelector('.fm-llm-roles')).not.toBeNull());
    const connections = root.querySelector<HTMLDetailsElement>('.fm-llm-connections');
    const roles = root.querySelector('.fm-llm-roles');
    expect(connections?.open).toBe(true);
    expect(connections).not.toBeNull();
    expect(roles).not.toBeNull();
    if (connections && roles)
      expect(
        connections.compareDocumentPosition(roles) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
  });

  it('splits the editor into keyboard-accessible sections', () => {
    mountEditor();

    expect(
      root.querySelector('.fm-settings-section-button[aria-current="page"]')?.textContent,
    ).toBe('Appearance');
    expect(numberInput('Font size (px)')).toBeInstanceOf(HTMLInputElement);
    expect(root.querySelector('.fm-settings-editor-body')?.textContent).not.toContain(
      'Keybindings',
    );

    openSection('Keybindings');

    expect(root.querySelectorAll('.fm-settings-keybinding-row')).toHaveLength(2);
    expect(root.querySelector('input[type="number"]')).toBeNull();
  });

  it('shows diagnostics in its own settings section', async () => {
    mountEditor();

    openSection('Diagnostics');

    expect(root.querySelector<HTMLElement>('.fm-settings-editor-body')?.dataset.section).toBe(
      'diagnostics',
    );
    await vi.waitFor(() => expect(root.querySelector('.diagnostics-view')).not.toBeNull());
  });

  it('persists automatic update checks and explains desktop-only installation', () => {
    const { onPreview } = mountEditor();

    openSection('Updates');

    expect(root.textContent).toContain(
      'Application updates are available only in the desktop app.',
    );
    const toggle = root.querySelector<HTMLInputElement>('.fm-app-update-settings input');
    expect(toggle?.checked).toBe(true);
    toggle?.click();
    expect(onPreview).toHaveBeenCalledWith(
      expect.objectContaining({ checkForUpdatesAutomatically: false }),
    );
  });

  it('persists the beta channel choice', async () => {
    const client = new MockFileManagerClient();
    Object.defineProperty(client, 'supportsAppUpdates', { value: true });
    vi.spyOn(client as FileManagerClient, 'getAppVersion').mockResolvedValue('0.1.5');
    const { onPreview } = mountEditor({ client });
    openSection('Updates');

    const toggles = root.querySelectorAll<HTMLInputElement>('.fm-app-update-settings input');
    expect(toggles[1]?.checked).toBe(false);
    toggles[1]?.click();
    expect(onPreview).toHaveBeenCalledWith(expect.objectContaining({ checkForBetaUpdates: true }));
  });

  it('checks for and installs an available signed desktop update on demand', async () => {
    const client = new MockFileManagerClient();
    Object.defineProperty(client, 'supportsAppUpdates', { value: true });
    vi.spyOn(client as FileManagerClient, 'getAppVersion').mockResolvedValue('0.1.5');
    const check = vi.spyOn(client as FileManagerClient, 'checkForAppUpdate').mockResolvedValue({
      currentVersion: '0.1.5',
      latestVersion: '0.1.6',
      update: { currentVersion: '0.1.5', version: '0.1.6', body: 'Update notes' },
    });
    const install = vi.spyOn(client, 'installAppUpdate').mockResolvedValue(undefined);
    mountEditor({ client });
    openSection('Updates');

    root.querySelector<HTMLButtonElement>('.fm-update-check')?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Version available online: 0.1.6'));
    expect(check).toHaveBeenCalledOnce();
    expect(root.textContent).toContain('Update notes');
    // The new version is named once; install sits beside "Check now" instead of in a sentence.
    expect(root.textContent).not.toContain('Procyon 0.1.6 is available.');
    const actions = root.querySelector('.fm-update-actions');
    expect(actions?.querySelector('.fm-update-check')).not.toBeNull();
    expect(actions?.querySelector('.fm-update-install')).not.toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-update-install')?.click();
    await vi.waitFor(() => expect(install).toHaveBeenCalledOnce());
  });

  it('shows the installed and online versions when the app is current', async () => {
    const client = new MockFileManagerClient();
    Object.defineProperty(client, 'supportsAppUpdates', { value: true });
    vi.spyOn(client as FileManagerClient, 'getAppVersion').mockResolvedValue('0.6.0');
    vi.spyOn(client as FileManagerClient, 'checkForAppUpdate').mockResolvedValue({
      currentVersion: '0.6.0',
      latestVersion: '0.6.0',
    });
    mountEditor({ client });
    openSection('Updates');

    await vi.waitFor(() => expect(root.textContent).toContain('Installed version: 0.6.0'));
    root.querySelector<HTMLButtonElement>('.fm-update-check')?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Procyon is up to date.'));
    expect(root.textContent).toContain('Version available online: 0.6.0');
  });

  it('shows only semantic activation until components are installed', async () => {
    const client = new MockFileManagerClient();
    const status = vi.spyOn(client, 'getSemanticComponentStatus');
    const library = vi.spyOn(client, 'getSemanticLibraryStatus');
    mountEditor({ client });

    await vi.waitFor(() => expect(status).toHaveBeenCalledOnce());
    openSection('Semantic (RAG)');

    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-management')).not.toBeNull());
    expect(root.textContent).toContain('Semantic components');
    await vi.waitFor(() => expect(status).toHaveBeenCalledOnce());
    expect(root.textContent).not.toContain('Semantic libraries');
    expect(root.textContent).not.toContain('Vocabularies');
    expect(library).not.toHaveBeenCalled();
  });

  it('preloads semantic settings without blocking Appearance or loading again on navigation', async () => {
    const client = new MockFileManagerClient();
    const originalStatus = client.getSemanticComponentStatus.bind(client);
    let finishLoad: (() => void) | undefined;
    const status = vi.spyOn(client, 'getSemanticComponentStatus').mockImplementation(async () => {
      await new Promise<void>((resolve) => {
        finishLoad = resolve;
      });
      return originalStatus();
    });

    mountEditor({ client });
    await vi.waitFor(() => expect(status).toHaveBeenCalledOnce());
    expect(root.textContent).toContain('Appearance');
    expect(numberInput('Font size (px)').value).toBe('13');
    openSection('Semantic (RAG)');
    expect(root.textContent).toContain('Loading');

    finishLoad?.();
    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-management')).not.toBeNull());
    openSection('Appearance');
    openSection('Semantic (RAG)');
    expect(status).toHaveBeenCalledOnce();
  });

  it('loads the generation profiles for the LLM section', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const profiles = vi.spyOn(client, 'listLlmProfiles');
    mountEditor({ client });

    await vi.waitFor(() => expect(profiles).toHaveBeenCalled());
    openSection('LLM (AI)');
    await vi.waitFor(() => expect(root.textContent).toContain('Provider preset'));
  });

  it('reveals semantic configuration after components are enabled', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    mountEditor({ client });
    openSection('Semantic (RAG)');

    await vi.waitFor(() => expect(root.textContent).toContain('Semantic library'));
    expect(root.textContent).toContain('Concept vocabularies');
    openSection('LLM (AI)');
    expect(root.textContent).toContain('Models by task');
    expect(root.textContent).toContain('Image generation');
    const ocr = [...root.querySelectorAll<HTMLDetailsElement>('.fm-settings-semantic-tools')].find(
      (section) =>
        section.querySelector('summary')?.textContent?.startsWith('Make scanned PDFs searchable'),
    );
    if (ocr === undefined) throw new Error('OCR section missing');
    await vi.waitFor(() =>
      expect(ocr.querySelector('summary')?.textContent).toBe(
        'Make scanned PDFs searchable (disabled)',
      ),
    );
    ocr.open = true;
    await vi.waitFor(() =>
      expect(ocr?.querySelector('.fm-semantic-ocr-management')).not.toBeNull(),
    );
    expect(ocr?.querySelectorAll('h4')).toHaveLength(0);
    expect(ocr?.querySelector('.fm-semantic-ocr-management')?.getAttribute('aria-label')).toBe(
      'Make scanned PDFs searchable',
    );
    expect(ocr?.querySelector('.fm-semantic-ocr-consent [role="checkbox"]')).not.toBeNull();
    ocr.querySelector<HTMLInputElement>('.fm-semantic-ocr-consent [role="checkbox"]')?.click();
    await vi.waitFor(() =>
      expect(ocr.querySelector('summary')?.textContent).toBe(
        'Make scanned PDFs searchable (enabled)',
      ),
    );
  });

  it('saves a changed generation profile through the main settings action', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const createProfile = vi.spyOn(client, 'createLlmProfile');
    const { onSave } = mountEditor({ client });
    openSection('LLM (AI)');

    await vi.waitFor(() => expect(root.textContent).toContain('Provider preset'));
    const nameInput = [...root.querySelectorAll<HTMLInputElement>('input')].find(
      (input) => input.value === 'Ollama' && !input.classList.contains('select-dropdown'),
    );
    if (nameInput === undefined) throw new Error('generation profile name input was not rendered');
    fireChange(nameInput, 'Local assistant');
    openSection('Appearance');

    expect(
      [...root.querySelectorAll<HTMLButtonElement>('.fm-llm-profile-actions button')].some(
        (button) => button.textContent?.trim() === 'Save',
      ),
    ).toBe(false);
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();

    await vi.waitFor(() => expect(createProfile).toHaveBeenCalledOnce());
    expect(createProfile.mock.calls[0]?.[0].name).toBe('Local assistant');
    await vi.waitFor(() => expect(onSave).toHaveBeenCalledOnce());
  });

  it('saves the visible first Ollama model through Settings without requiring a dropdown change', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    vi.spyOn(client, 'discoverLlmProfileDraftModels').mockResolvedValue([
      'llama3.2:3b',
      'qwen3:14b',
    ]);
    const createProfile = vi.spyOn(client, 'createLlmProfile');
    const { onSave } = mountEditor({ client });
    openSection('LLM (AI)');

    await vi.waitFor(() => {
      const model = [...root.querySelectorAll<HTMLButtonElement>('button.select-dropdown')].find(
        (button) => button.textContent === 'llama3.2:3b',
      );
      expect(model).not.toBeUndefined();
    });
    const save = root.querySelector<HTMLButtonElement>('.fm-settings-save');
    expect(save?.disabled).toBe(false);
    save?.click();
    await vi.waitFor(() => expect(createProfile).toHaveBeenCalledOnce());
    expect(createProfile.mock.calls[0]?.[0]).toEqual(
      expect.objectContaining({ preset: 'ollama', model: 'llama3.2:3b' }),
    );
    await vi.waitFor(() => expect(onSave).toHaveBeenCalledOnce());
  });

  it('renders initial appearance values from the loaded settings', () => {
    mountEditor({ settings: fixtureSettings({ fontSize: 17, rowHeight: 30 }) });

    expect(numberInput('Font size (px)').value).toBe('17');
    expect(numberInput('Row height (px)').value).toBe('30');
  });

  it('offers every supported language', () => {
    const { onPreview } = mountEditor();
    root.querySelectorAll<HTMLButtonElement>('button.select-dropdown')[0]?.click();
    m.redraw.sync();

    expect(root.textContent).toContain('English');
    expect(root.textContent).toContain('Dutch');
    expect(root.textContent).toContain('German');
    expect(root.textContent).toContain('French');
    expect(root.textContent).toContain('Spanish');
    expect(root.textContent).toContain('Italian');
    expect(root.textContent).toContain('Portuguese');
    expect(root.textContent).toContain('Polish');

    Array.from(root.querySelectorAll('li'))
      .find((item) => item.textContent === 'German')
      ?.click();
    expect(onPreview).toHaveBeenCalledWith(expect.objectContaining({ language: 'de' }));
  });

  it('renders without throwing when a plugin has no icon theme (backend sends null, not undefined)', () => {
    // The JSON DTO serializes an absent Option<T> field as null, though `PluginDescriptor` models it as `undefined`.
    const pluginWithNullIconTheme = {
      id: 'sample.plugin',
      name: 'Sample',
      version: '1.0.0',
      description: '',
      enabled: true,
      iconTheme: null,
    } as unknown as PluginDescriptor;

    expect(() => mountEditor({ plugins: [pluginWithNullIconTheme] })).not.toThrow();
  });

  it('previews an edited field immediately without saving', () => {
    const { onPreview, onSave } = mountEditor();

    fireChange(numberInput('Font size (px)'), '20');

    expect(onPreview).toHaveBeenCalledWith(expect.objectContaining({ fontSize: 20 }));
    expect(onSave).not.toHaveBeenCalled();
  });

  it('reverts the draft and calls onCancel without persisting', () => {
    const { onCancel, onSave } = mountEditor();

    fireChange(numberInput('Font size (px)'), '20');
    root.querySelector<HTMLButtonElement>('.fm-settings-cancel')?.click();
    m.redraw.sync();

    expect(onCancel).toHaveBeenCalledOnce();
    expect(onSave).not.toHaveBeenCalled();
    expect(numberInput('Font size (px)').value).toBe('13');
  });

  it('saves the whole edited document as one call', async () => {
    const { onSave } = mountEditor();

    fireChange(numberInput('Font size (px)'), '20');
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    m.redraw.sync();

    await vi.waitFor(() =>
      expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ fontSize: 20 })),
    );
  });

  it('persists a staged toolbar layout only when the settings are saved', async () => {
    const client = new MockFileManagerClient();
    const { onSave } = mountEditor({ client });
    openSection('Appearance');
    await vi.waitFor(() =>
      expect(root.querySelectorAll('.toolbar-transfer-item').length).toBeGreaterThan(0),
    );
    root.querySelector<HTMLButtonElement>('.toolbar-transfer-item')?.click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.toolbar-transfer-remove')?.disabled).toBe(
        false,
      ),
    );
    root.querySelector<HTMLButtonElement>('.toolbar-transfer-remove')?.click();
    m.redraw.sync();
    // Editing stages the change: nothing is saved while the dialog is still open.
    expect(await client.getToolbarLayout()).toBeUndefined();
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    m.redraw.sync();
    await vi.waitFor(() => expect(onSave).toHaveBeenCalledOnce());
    await vi.waitFor(async () =>
      expect((await client.getToolbarLayout())?.items[0]).toEqual({
        kind: 'action',
        actionId: 'client.forward',
        labels: 'icon',
      }),
    );
  });

  it('discards a staged toolbar layout on cancel', async () => {
    const client = new MockFileManagerClient();
    const { onCancel } = mountEditor({ client });
    openSection('Appearance');
    await vi.waitFor(() =>
      expect(root.querySelectorAll('.toolbar-transfer-item').length).toBeGreaterThan(0),
    );
    root.querySelector<HTMLButtonElement>('.toolbar-transfer-item')?.click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.toolbar-transfer-remove')?.disabled).toBe(
        false,
      ),
    );
    root.querySelector<HTMLButtonElement>('.toolbar-transfer-remove')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-settings-cancel')?.click();
    m.redraw.sync();
    expect(onCancel).toHaveBeenCalledOnce();
    expect(await client.getToolbarLayout()).toBeUndefined();
  });

  /** Adds an MCP server with one secret through the form of the open section. */
  async function addServerWithSecret(client: MockFileManagerClient): Promise<void> {
    const texts = (): HTMLInputElement[] => [
      ...root.querySelectorAll<HTMLInputElement>('.fm-mcp-add input[type=text]'),
    ];
    fireChange(texts()[0] as HTMLInputElement, 'notes');
    fireChange(texts()[1] as HTMLInputElement, 'my-server');
    const addSecret = [
      ...root.querySelectorAll<HTMLElement>('.fm-mcp-add button, .fm-mcp-add a'),
    ].find((element) => element.textContent?.trim() === 'Add environment value');
    addSecret?.click();
    m.redraw.sync();
    const secret = [...root.querySelectorAll<HTMLInputElement>('.fm-mcp-secret input')];
    fireChange(secret[0] as HTMLInputElement, 'API_KEY');
    fireChange(secret[1] as HTMLInputElement, 'hunter2');
    [...root.querySelectorAll<HTMLElement>('.fm-mcp-add button, .fm-mcp-add a')]
      .find((element) => element.textContent?.trim() === 'Add server')
      ?.click();
    await vi.waitFor(() => expect(client.storeMcpSecret).toHaveBeenCalled());
  }

  it('discards the secrets stored for an MCP server that is never saved, when cancelled', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'storeMcpSecret').mockResolvedValue('ref-9');
    const discard = vi.spyOn(client, 'discardMcpSecret').mockResolvedValue(true);
    const { onCancel } = mountEditor({ client });
    // The terminal and assistant settings are a part of the Files section.
    openSection('Files & operations');
    openSection('Terminal');
    await addServerWithSecret(client);
    expect(discard).not.toHaveBeenCalled();
    root.querySelector<HTMLButtonElement>('.fm-settings-cancel')?.click();
    m.redraw.sync();
    expect(onCancel).toHaveBeenCalledOnce();
    expect(discard).toHaveBeenCalledWith('ref-9');
  });

  it('also discards them when the dialog is closed after a save that did not keep the server', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'storeMcpSecret').mockResolvedValue('ref-9');
    const discard = vi.spyOn(client, 'discardMcpSecret').mockResolvedValue(true);
    mountEditor({ client });
    // The terminal and assistant settings are a part of the Files section.
    openSection('Files & operations');
    openSection('Terminal');
    await addServerWithSecret(client);
    // Closing the dialog, however it happens, ends with what nothing uses being discarded.
    m.mount(root, null);
    expect(discard).toHaveBeenCalledWith('ref-9');
  });

  it('saves a plugin enabled via Plugin Management instead of reverting it (regression)', async () => {
    // Plugin Management's toggle persists directly to the backend, bypassing the draft entirely
    // (see handleTogglePlugin's doc comment) - so this must not send the dialog's stale opening
    // snapshot of `enabledPlugins` back to the backend and silently re-disable the plugin.
    const onTogglePlugin = vi.fn().mockResolvedValue(undefined);
    const plugin: PluginDescriptor = {
      id: 'catppuccin.icons',
      name: 'Catppuccin Icons',
      version: '1.0.0',
      description: '',
      enabled: false,
    };
    const { onSave } = mountEditor({ plugins: [plugin], onTogglePlugin });

    openSection('Plugins');
    root.querySelector<HTMLInputElement>('.fm-plugin-toggle input')?.click();
    await Promise.resolve();
    await Promise.resolve();
    m.redraw.sync();
    expect(onTogglePlugin).toHaveBeenCalledWith('catppuccin.icons', true);

    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    m.redraw.sync();

    await vi.waitFor(() =>
      expect(onSave).toHaveBeenCalledWith(
        expect.objectContaining({ enabledPlugins: ['catppuccin.icons'] }),
      ),
    );
  });

  it('keeps the draft visible and shows an error when saving fails', async () => {
    const onSave = vi.fn().mockRejectedValue(new Error('backend refused the request'));
    mountEditor({ onSave });

    fireChange(numberInput('Font size (px)'), '20');
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    await Promise.resolve();
    await Promise.resolve();
    m.redraw.sync();

    expect(root.querySelector('.fm-settings-save-error')?.textContent).toBe(
      'backend refused the request',
    );
    expect(numberInput('Font size (px)').value).toBe('20');
  });

  it('disables saving and shows a validation message for an out-of-range field', () => {
    mountEditor();

    fireChange(numberInput('Font size (px)'), '4');

    expect(root.querySelector('.fm-settings-validation-errors')?.textContent).toContain(
      'Font size',
    );
    expect(root.querySelector<HTMLButtonElement>('.fm-settings-save')?.disabled).toBe(true);
  });

  it('lists the effective keybindings and flags a conflict between two actions', () => {
    mountEditor({
      settings: fixtureSettings({ keybindings: { 'core.copy': 'F2' } }),
    });
    openSection('Keybindings');

    const rows = [...root.querySelectorAll('.fm-settings-keybinding-row')];
    expect(rows).toHaveLength(2);
    const conflicted = rows.filter((row) => row.getAttribute('data-conflict') === 'true');
    expect(conflicted.map((row) => row.getAttribute('data-action-id')).sort()).toEqual([
      'core.copy',
      'core.rename',
    ]);
    expect(root.querySelector('.fm-settings-keybinding-conflicts')?.textContent).toContain('F2');
  });

  it('filters the keybindings by action name or shortcut', async () => {
    mountEditor({ settings: fixtureSettings({}) });
    openSection('Keybindings');
    const filter = root.querySelector<HTMLInputElement>('.fm-settings-keybinding-filter input');
    if (filter === null) throw new Error('keybinding filter missing');
    filter.value = 'rename';
    filter.dispatchEvent(new Event('input', { bubbles: true }));
    m.redraw.sync();
    expect(
      [...root.querySelectorAll('.fm-settings-keybinding-row')].map((row) =>
        row.getAttribute('data-action-id'),
      ),
    ).toEqual(['core.rename']);
  });

  it('embeds plugin management for enable/disable rather than a second path', () => {
    mountEditor({
      plugins: [
        {
          id: 'example.plugin',
          name: 'Example plugin',
          version: '1.0.0',
          description: 'An example plugin.',
          enabled: true,
        },
      ],
    });
    openSection('Plugins');

    expect(root.querySelector('.fm-plugin-row strong')?.textContent).toBe('Example plugin');
  });
});

describe('Files & operations submenu', () => {
  function clickButton(text: string): void {
    const button = [...root.querySelectorAll('button')].find(
      (candidate) => candidate.textContent?.trim() === text,
    );
    if (button === undefined) throw new Error(`no button ${text}`);
    button.click();
    m.redraw.sync();
  }

  it('shows the file templates part without rendering errors', () => {
    const errors = vi.spyOn(console, 'error');
    const warnings = vi.spyOn(console, 'warn');
    mountEditor({
      settings: fixtureSettings({ fileTemplates: DEFAULT_FILE_TEMPLATES.slice(0, 3) }),
    });
    clickButton('Files & operations');
    clickButton('File templates');
    expect(root.querySelector('.fm-file-templates__select')).not.toBeNull();
    expect(root.querySelector('.fm-file-template')).not.toBeNull();
    expect(errors).not.toHaveBeenCalled();
    expect(warnings).not.toHaveBeenCalled();
  });

  it('saves the Document Hub folder and exclusion text areas one item per line', async () => {
    const { onSave } = mountEditor();
    clickButton('Files & operations');
    clickButton('Document hub');
    const [folders, files, excludedFolders] = root.querySelectorAll('textarea');
    if (!folders || !files || !excludedFolders) throw new Error('expected three hub text areas');

    expect(folders.value).toBe('~');
    expect(files.value).toContain('README.md\nLICENSE.txt');
    fireChange(folders, '~/Work Docs\n\n~/Downloads');
    fireChange(files, 'README.md\nProject, archived.txt');
    fireChange(excludedFolders, 'node_modules\nBuild Output');
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();

    await vi.waitFor(() =>
      expect(onSave).toHaveBeenCalledWith(
        expect.objectContaining({
          documentHub: expect.objectContaining({
            basePaths: ['~/Work Docs', '~/Downloads'],
            excludedFileNames: ['README.md', 'Project, archived.txt'],
            excludedDirectoryNames: ['node_modules', 'Build Output'],
          }),
        }),
      ),
    );
  });

  it('starts a section at its top after scrolling another one', () => {
    mountEditor();
    const body = root.querySelector<HTMLElement>('.fm-settings-editor-body');
    if (body === null) throw new Error('no settings body');
    body.scrollTop = 300;
    clickButton('Keybindings');
    expect(body.scrollTop).toBe(0);
  });
});
