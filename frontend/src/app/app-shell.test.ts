import m from 'mithril';
import { ThemeManager, Toast } from 'mithril-materialized';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createFileManagerClient } from '../api/client/create-client';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import { ApiError } from '../api/fetch-mutator';
import { DEFAULT_MAP_SETTINGS } from '../features/map/map-settings';
import { decodeViewerRequest } from '../features/preview/viewer-window';
import type { DirectorySnapshot, EntrySummary, Location, Operation } from '../models';
import { encodeDiskUsageTree } from '../models';
import type { EditableFile } from '../models/requests';
import {
  DEFAULT_AGENT_PERMISSIONS,
  DEFAULT_DIRECTORY_TREE_SETTINGS,
  DEFAULT_DOCUMENT_HUB_SETTINGS,
  DEFAULT_LIGHTBOX_SETTINGS,
  DEFAULT_PHOTO_TAG_SETTINGS,
  DEFAULT_PICTURE_INFO_SETTINGS,
} from '../models/settings';
import {
  AppShell,
  knowledgeEvidencePage,
  locationForPath,
  removeDiskUsageNodes,
  respectSystemLocationReadOnly,
} from './app-shell';

const DISMISSED_OPERATIONS_STORAGE_KEY = 'fm.dismissedOperationIds';
const WALKTHROUGH_INVITATION_STORAGE_KEY = 'procyon.walkthroughInvitationShown';

describe('knowledgeEvidencePage', () => {
  it('maps PDF and presentation provenance to one-based preview pages', () => {
    expect(knowledgeEvidencePage('{"kind":"pdfBlock","page_number":37,"block_index":2}')).toBe(37);
    expect(knowledgeEvidencePage('{"kind":"slide","slideNumber":12,"shape_index":4}')).toBe(12);
  });

  it('maps chunk provenance wrappers to the first preview page', () => {
    expect(
      knowledgeEvidencePage(
        '{"kind":"exact","value":{"kind":"pdfBlock","page_number":37,"block_index":2}}',
      ),
    ).toBe(37);
    expect(
      knowledgeEvidencePage(
        '{"kind":"exact","value":{"kind":"pdfImage","page_number":3,"image_index":1}}',
      ),
    ).toBe(3);
    expect(
      knowledgeEvidencePage('{"kind":"exact","value":{"kind":"pdfPageRender","page_number":3}}'),
    ).toBe(3);
    expect(
      knowledgeEvidencePage(
        '{"kind":"span","first":{"kind":"pdfBlock","page_number":41,"block_index":3},' +
          '"last":{"kind":"pdfBlock","page_number":42,"block_index":0}}',
      ),
    ).toBe(41);
  });

  it('ignores malformed or non-page provenance', () => {
    expect(knowledgeEvidencePage('{"kind":"textLines","start_line":4}')).toBeUndefined();
    expect(knowledgeEvidencePage('not json')).toBeUndefined();
  });
});

describe('respectSystemLocationReadOnly', () => {
  it('makes a detected read-only network mount non-writable', () => {
    const mount = { providerId: 'local', uri: 'file:///Volumes/Reference' } as const;
    const location = { providerId: 'local', uri: 'file:///Volumes/Reference/Manuals' } as const;
    expect(
      respectSystemLocationReadOnly(
        { state: { type: 'loaded' }, entries: [], location, writable: true, hasMore: false },
        [
          {
            name: 'Reference',
            kind: 'network',
            location: mount,
            protocol: 'smb',
            readOnly: true,
          },
        ],
      ).writable,
    ).toBe(false);
  });
});

describe('locationForPath', () => {
  const archive = {
    providerId: 'archive',
    uri: 'archive:///home/erik/My%20Comic.zip!/chapter',
  } as const;

  it('maps outer archive breadcrumbs back to local filesystem locations', () => {
    expect(locationForPath(archive, '/home/erik')).toEqual({
      providerId: 'local',
      uri: 'file:///home/erik',
    });
  });

  it('maps the archive and inner breadcrumbs to archive locations', () => {
    expect(locationForPath(archive, '/home/erik/My Comic.zip!')).toEqual({
      providerId: 'archive',
      uri: 'archive:///home/erik/My%20Comic.zip!/',
    });
    expect(locationForPath(archive, '/home/erik/My Comic.zip!/chapter')).toEqual({
      providerId: 'archive',
      uri: 'archive:///home/erik/My%20Comic.zip!/chapter',
    });
  });

  const local = { providerId: 'local', uri: 'file:///Users/erik/projects' } as const;

  it('maps a Windows network path to a file URI with the host as authority', () => {
    expect(
      locationForPath(local, '\\\\tsn.tno.nl\\RA-Data\\Express\\vmgdata-R\\v2612 kaliningrad'),
    ).toEqual({
      providerId: 'local',
      uri: 'file://tsn.tno.nl/RA-Data/Express/vmgdata-R/v2612%20kaliningrad',
    });
  });

  it('keeps the network host when a breadcrumb inside a network location is clicked', () => {
    const network = { providerId: 'local', uri: 'file://tsn.tno.nl/RA-Data/Express' } as const;
    expect(locationForPath(network, '//tsn.tno.nl/RA-Data')).toEqual({
      providerId: 'local',
      uri: 'file://tsn.tno.nl/RA-Data',
    });
  });

  it('drops the network host when a drive path is typed from a network location', () => {
    const network = { providerId: 'local', uri: 'file://tsn.tno.nl/RA-Data/Express' } as const;
    expect(locationForPath(network, 'C:\\Users').uri).toBe('file:///C:/Users');
  });

  it('expands a bare ~ to the home directory when known', () => {
    expect(locationForPath(local, '~', '/Users/erik')).toEqual({
      providerId: 'local',
      uri: 'file:///Users/erik',
    });
  });

  it('expands ~/... to a path under the home directory', () => {
    expect(locationForPath(local, '~/.codex', '/Users/erik')).toEqual({
      providerId: 'local',
      uri: 'file:///Users/erik/.codex',
    });
  });

  it('leaves a leading ~ untouched when the home directory is unknown', () => {
    expect(locationForPath(local, '~/.codex')).toEqual({
      providerId: 'local',
      uri: 'file:///~/.codex',
    });
  });

  it('does not expand ~ for a non-local provider, which may have its own convention', () => {
    const sftp = { providerId: 'sftp', uri: 'sftp://host/home/erik' } as const;
    expect(locationForPath(sftp, '~/uploads', '/Users/erik')).toEqual({
      providerId: 'sftp',
      uri: 'sftp://host/~/uploads',
    });
  });
});

let root: HTMLElement;

class TestEventSource extends EventTarget {
  close(): void {}
}

function mountShell(runtime: 'http' | 'tauri' | 'mock' = 'http'): void {
  m.mount(root, { view: () => m(AppShell, { runtime, client: createFileManagerClient(runtime) }) });
}

function directoryRowNamed(
  container: ParentNode | null | undefined,
  name: string,
): HTMLElement | undefined {
  if (container === null || container === undefined) return undefined;
  return [...container.querySelectorAll<HTMLElement>('.fm-directory-row')].find(
    (row) => row.querySelector('.fm-entry-name [title]')?.getAttribute('title') === name,
  );
}

function treeRowNamed(name: string): HTMLElement | undefined {
  return [...root.querySelectorAll<HTMLElement>('.fm-tree-row')].find(
    (row) => row.querySelector('.fm-tree-row-name')?.textContent === name,
  );
}

/** The colour-theme picker: a Materialized select labelled "Theme" in the appearance section. */
function themeTrigger(container: HTMLElement = root): HTMLButtonElement | undefined {
  return [...container.querySelectorAll<HTMLButtonElement>('button.select-dropdown')].find(
    (button) => button.closest('.input-field')?.querySelector('label')?.textContent === 'Theme',
  );
}

/** Opens the theme picker and chooses an option by its visible label. */
function chooseTheme(label: string, container: HTMLElement = root): void {
  const trigger = themeTrigger(container);
  if (!trigger) throw new Error('no theme picker in the appearance settings');
  trigger.click();
  m.redraw.sync();
  const option = [...container.querySelectorAll<HTMLLIElement>('.select-dropdown li')].find(
    (item) => item.textContent?.trim() === label,
  );
  if (!option) throw new Error(`no theme option "${label}"`);
  option.click();
  m.redraw.sync();
}

/**
 * Opens the settings disclosure and waits for the (async) initial settings
 * load to complete, since the settings editor only renders once
 * `currentSettings` is available (§0083).
 */
async function openAppearanceSettings(container: HTMLElement = root): Promise<void> {
  container.querySelector<HTMLElement>('.fm-settings-button')?.click();
  m.redraw.sync();
  await vi.waitFor(() => expect(themeTrigger(container)).toBeDefined());
}

function openSettingsSection(label: string, container: HTMLElement = root): void {
  const button = [
    ...container.querySelectorAll<HTMLButtonElement>('.fm-settings-section-button'),
  ].find((candidate) => candidate.textContent?.trim() === label);
  if (!button) throw new Error(`no settings section labelled "${label}"`);
  button.click();
  m.redraw.sync();
}

/** Opens the workspace switcher disclosure in the toolbar (task 0084). */
async function openWorkspaceSwitcher(container: HTMLElement = root): Promise<void> {
  container.querySelector<HTMLElement>('.fm-workspace-switcher-button')?.click();
  m.redraw.sync();
  await vi.waitFor(() => expect(container.querySelector('.fm-workspace-switcher')).not.toBeNull());
}

async function toolbarButton(
  label: string,
  container: HTMLElement = root,
): Promise<HTMLButtonElement> {
  return vi.waitFor(() => {
    const button = container.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
    expect(button).not.toBeNull();
    return button as HTMLButtonElement;
  });
}

async function openOperationCentre(container: HTMLElement = root): Promise<void> {
  await vi.waitFor(() =>
    expect(
      container.querySelector<HTMLButtonElement>('.fm-operation-centre-button')?.disabled,
    ).toBe(false),
  );
  // The three-second auto-open timer updates component state before Mithril's scheduled redraw.
  // Synchronize first so a stale "closed" button cannot toggle the already-open centre closed.
  m.redraw.sync();
  const button = container.querySelector<HTMLButtonElement>('.fm-operation-centre-button');
  if (button?.getAttribute('aria-pressed') !== 'true') {
    button?.click();
    m.redraw.sync();
  }
  await vi.waitFor(() =>
    expect(
      container
        .querySelector<HTMLButtonElement>('.fm-operation-centre-button')
        ?.getAttribute('aria-pressed'),
    ).toBe('true'),
  );
}

let fullToolbarSpy: ReturnType<typeof vi.spyOn> | undefined;

beforeEach(() => {
  vi.stubGlobal('EventSource', TestEventSource);
  // Recently used commands are kept between runs and would lead the command palette.
  localStorage.removeItem('fm.recentCommands');
  // The real default is the compact toolbar; most tests drive the full set of toolbar buttons.
  const originalGetSettings = MockFileManagerClient.prototype.getSettings;
  fullToolbarSpy = vi
    .spyOn(MockFileManagerClient.prototype, 'getSettings')
    .mockImplementation(async function (this: MockFileManagerClient, signal?: AbortSignal) {
      return { ...(await originalGetSettings.call(this, signal)), compactToolbar: false };
    });
  globalThis.localStorage?.removeItem(DISMISSED_OPERATIONS_STORAGE_KEY);
  globalThis.localStorage?.removeItem(WALKTHROUGH_INVITATION_STORAGE_KEY);
  for (let index = localStorage.length - 1; index >= 0; index -= 1) {
    const key = localStorage.key(index);
    if (key?.startsWith('procyon.basket.')) localStorage.removeItem(key);
  }
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  fullToolbarSpy?.mockRestore();
  vi.unstubAllGlobals();
  m.mount(root, null);
  root.remove();
  document.querySelectorAll('.toast').forEach((toast) => {
    toast.remove();
  });
  globalThis.localStorage?.removeItem(DISMISSED_OPERATIONS_STORAGE_KEY);
  globalThis.localStorage?.removeItem(WALKTHROUGH_INVITATION_STORAGE_KEY);
  document.documentElement.removeAttribute('data-theme');
});

/**
 * The "Find by concept" button only renders after the dialog's async availability check resolves,
 * so under load a bare query-and-click is a silent no-op. Wait for it before clicking.
 */
async function clickFindByConcept(): Promise<void> {
  const conceptButton = () =>
    [...document.querySelectorAll<HTMLButtonElement>('.fm-find-files-modes button')].find(
      (button) => button.textContent === 'Find by concept',
    );
  await vi.waitFor(() => expect(conceptButton()).not.toBeUndefined());
  conceptButton()?.click();
}

/** Opens the context menu's Tools submenu and returns its item with `label` (task 0457 follow-up). */
async function contextMenuItemInTools(
  root: HTMLElement,
  label: string,
): Promise<HTMLButtonElement | undefined> {
  const labelOf = (button: Element) =>
    button.querySelector('.fm-context-menu-label')?.textContent ?? '';
  const group = [...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-submenu')].find(
    (button) => labelOf(button) === 'Tools',
  );
  group?.click();
  m.redraw.sync();
  await vi.waitFor(() => expect(root.querySelector('#fm-group-submenu')).not.toBeNull());
  return [
    ...root.querySelectorAll<HTMLButtonElement>('#fm-group-submenu .fm-context-menu-item'),
  ].find((button) => labelOf(button) === label);
}

describe('AppShell', () => {
  it('opens the first-run cloud choice in the existing consent editor', async () => {
    const client = new MockFileManagerClient();
    const discoverDraftModels = vi.spyOn(client, 'discoverLlmProfileDraftModels');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    const cloudChoice = () =>
      [...root.querySelectorAll<HTMLButtonElement>('.fm-first-run-llm button')].find(
        (button) => button.textContent === 'Connect a cloud provider',
      );
    await vi.waitFor(() => expect(cloudChoice()).toBeDefined());
    cloudChoice()?.click();
    await vi.waitFor(() => {
      const settings = root.querySelector('.fm-llm-settings:not([hidden])');
      expect(settings?.textContent).toContain(
        'I consent to sending this content to this endpoint.',
      );
      expect(
        [...(settings?.querySelectorAll<HTMLInputElement>('input') ?? [])].some(
          (input) => input.value === 'https://api.openai.com',
        ),
      ).toBe(true);
    });
    expect(discoverDraftModels).not.toHaveBeenCalled();
    expect(await client.listLlmProfiles()).toEqual([]);
  });

  it('keeps only navigation, search, workspaces and the palette in the compact toolbar', async () => {
    const client = new MockFileManagerClient();
    const settings = await client.getSettings();
    vi.spyOn(client, 'getSettings').mockResolvedValue({ ...settings, compactToolbar: true });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.querySelector('.fm-workspace')).not.toBeNull());
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-toolbar-overflow-button')).not.toBeNull(),
    );

    for (const hidden of [
      '.fm-basket-add-button',
      '.fm-basket-open-button',
      '.fm-settings-button',
      '.fm-operation-centre-button',
    ]) {
      expect(root.querySelector(`.fm-workspace-toolbar ${hidden}`)).toBeNull();
    }
    expect(root.querySelector('.fm-workspace-toolbar .fm-command-palette-trigger')).not.toBeNull();
    expect(
      root.querySelector('.fm-workspace-toolbar .fm-workspace-switcher-button'),
    ).not.toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-toolbar-overflow-button')?.click();
    m.redraw.sync();
    const labels = [...root.querySelectorAll('.fm-toolbar-overflow-item')].map((item) =>
      item.querySelector('.fm-toolbar-overflow-label')?.textContent?.trim(),
    );
    expect(
      [...root.querySelectorAll('.fm-toolbar-overflow-item .fm-menu-shortcut')].some((shortcut) =>
        shortcut.textContent?.endsWith('+Z'),
      ),
    ).toBe(true);
    expect(labels).toEqual(
      expect.arrayContaining([
        'Settings',
        'Compare panes',
        'Operations',
        'Synchronized browsing: off',
      ]),
    );
    root.querySelector<HTMLButtonElement>('.fm-toolbar-overflow-item:last-child')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-toolbar-overflow-menu')).toBeNull();
  });

  for (const runtime of ['mock', 'http', 'tauri'] as const) {
    it(`offers a non-modal, silent walkthrough once a fresh ${runtime} workspace opens`, async () => {
      const client = new MockFileManagerClient();
      const capabilities = await client.getRuntimeCapabilities();
      vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
        ...capabilities,
        freshInstall: true,
      });
      m.mount(root, { view: () => m(AppShell, { runtime, client }) });
      await vi.waitFor(() =>
        expect(root.querySelector('.fm-walkthrough-invitation')).not.toBeNull(),
      );
      expect(root.querySelector('.fm-walkthrough-panel')).toBeNull();
      expect(root.querySelector('.fm-workspace')).not.toBeNull();
      expect(localStorage.getItem(WALKTHROUGH_INVITATION_STORAGE_KEY)).toBe('1');
      root.querySelector<HTMLButtonElement>('.fm-walkthrough-invitation button')?.click();
      m.redraw.sync();
      expect(root.querySelector('video[controls]:not([autoplay])')).not.toBeNull();
      m.mount(root, null);
      m.mount(root, { view: () => m(AppShell, { runtime, client }) });
      await vi.waitFor(() => expect(root.querySelector('.fm-workspace')).not.toBeNull());
      expect(root.querySelector('.fm-walkthrough-invitation')).toBeNull();
    });
  }

  it('keeps the invitation dismissed when a fresh-install window is reopened', async () => {
    const client = new MockFileManagerClient();
    const capabilities = await client.getRuntimeCapabilities();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...capabilities,
      freshInstall: true,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.querySelector('.fm-walkthrough-invitation')).not.toBeNull());
    expect(
      root.querySelector('.fm-walkthrough-invitation-dismiss svg[aria-hidden="true"]'),
    ).not.toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-walkthrough-invitation button[aria-label]')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-walkthrough-invitation')).toBeNull();
    m.mount(root, null);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.querySelector('.fm-workspace')).not.toBeNull());
    expect(root.querySelector('.fm-walkthrough-invitation')).toBeNull();
  });

  it('does not consume the invitation when the initial workspace fails to open', async () => {
    const client = new MockFileManagerClient();
    const capabilities = await client.getRuntimeCapabilities();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...capabilities,
      freshInstall: true,
    });
    vi.spyOn(client, 'startWorkspace').mockRejectedValue(new Error('Workspace unavailable'));
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Workspace unavailable'));
    expect(root.querySelector('.fm-walkthrough-invitation')).toBeNull();
    expect(localStorage.getItem(WALKTHROUGH_INVITATION_STORAGE_KEY)).toBeNull();
  });

  it('never invites an existing installation even without a local marker', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.querySelector('.fm-workspace')).not.toBeNull());
    expect(root.querySelector('.fm-walkthrough-invitation')).toBeNull();
    expect(localStorage.getItem(WALKTHROUGH_INVITATION_STORAGE_KEY)).toBeNull();
  });

  it('opens the bundled guide catalog in both mock and HTTP hosts', () => {
    for (const runtime of ['mock', 'http'] as const) {
      m.mount(root, {
        view: () => m(AppShell, { runtime, client: new MockFileManagerClient() }),
      });
      m.redraw.sync();
      root.querySelector<HTMLButtonElement>('.fm-help-trigger')?.click();
      m.redraw.sync();
      expect(root.querySelectorAll('.fm-walkthrough-nav button')).toHaveLength(7);
      expect(root.querySelector('video[controls][preload="none"]')).not.toBeNull();
      m.mount(root, null);
    }
  });

  it('places the macOS brand and commands in one overlay toolbar without changing other hosts', async () => {
    const client = new MockFileManagerClient();
    const capabilities = await client.getRuntimeCapabilities();
    const runtimeCapabilities = vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...capabilities,
      platform: 'macos',
      runtime: 'tauri',
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-app-shell')?.getAttribute('data-mac-titlebar-overlay')).toBe(
        'true',
      ),
    );
    const toolbar = root.querySelector('.fm-workspace-toolbar');
    expect(root.querySelector('.fm-titlebar-spacer')).toBeNull();
    expect(toolbar?.firstElementChild?.classList.contains('fm-mac-toolbar-brand')).toBe(true);
    expect(toolbar?.querySelector('.fm-mac-toolbar-icon')).not.toBeNull();
    expect(toolbar?.querySelector('.fm-command-palette-trigger')).not.toBeNull();
    const dragSpace = toolbar?.querySelector('.fm-toolbar-spacer');
    expect(toolbar?.hasAttribute('data-tauri-drag-region')).toBe(true);
    expect(dragSpace?.hasAttribute('data-tauri-drag-region')).toBe(true);
    expect(
      dragSpace?.previousElementSibling?.querySelector('.fm-command-palette-trigger'),
    ).not.toBeNull();
    // The activity counter is now the first icon after the spacer, before the workspace
    // switcher, so an empty activity no longer leaves a gap at the far-right edge.
    expect(dragSpace?.nextElementSibling?.classList.contains('fm-activity-anchor')).toBe(true);
    const switcher = toolbar?.querySelector('.fm-workspace-switcher-button');
    expect(switcher).not.toBeNull();
    expect(
      (dragSpace?.nextElementSibling?.compareDocumentPosition(switcher as Node) ?? 0) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    m.mount(root, null);
    runtimeCapabilities.mockResolvedValue({
      ...capabilities,
      platform: 'windows',
      runtime: 'tauri',
    });
    const userAgent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(root.querySelector('.fm-windows-titlebar')).not.toBeNull());
    expect(root.querySelector('.fm-mac-toolbar-brand')).toBeNull();
    expect(
      root.querySelector('.fm-workspace-toolbar')?.hasAttribute('data-tauri-drag-region'),
    ).toBe(false);
    expect(root.querySelector('.fm-workspace-toolbar .fm-navigation-controls')).not.toBeNull();

    m.mount(root, null);
    userAgent.mockRestore();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    expect(root.querySelector('.fm-mac-toolbar-brand')).toBeNull();
    expect(root.querySelector('.fm-workspace-toolbar .fm-navigation-controls')).not.toBeNull();
  });

  it('serializes initial pane loads that target the same protected location', async () => {
    const client = new MockFileManagerClient();
    const originalStartWorkspace = client.startWorkspace.bind(client);
    vi.spyOn(client, 'startWorkspace').mockImplementation(async (workspaceId, signal) => {
      const workspace = await originalStartWorkspace(workspaceId, signal);
      const leftPane = workspace.panesById.left;
      const rightPane = workspace.panesById.right;
      const leftTab = leftPane?.tabsById[leftPane.activeTabId];
      const rightTab = rightPane?.tabsById[rightPane.activeTabId];
      if (
        leftPane === undefined ||
        rightPane === undefined ||
        leftTab === undefined ||
        rightTab === undefined
      ) {
        throw new Error('expected two active pane tabs');
      }
      return {
        ...workspace,
        panesById: {
          ...workspace.panesById,
          right: {
            ...rightPane,
            tabsById: {
              ...rightPane.tabsById,
              [rightTab.id]: { ...rightTab, location: leftTab.location },
            },
          },
        },
      };
    });
    const listDirectory = vi.spyOn(client, 'listDirectory');
    const originalListDirectory = listDirectory.getMockImplementation();
    let releaseFirstLoad: (() => void) | undefined;
    const firstLoadGate = new Promise<void>((resolve) => {
      releaseFirstLoad = resolve;
    });
    let callCount = 0;
    listDirectory.mockImplementation(async (request, signal) => {
      callCount += 1;
      if (callCount === 1) await firstLoadGate;
      if (originalListDirectory === undefined)
        throw new Error('missing listDirectory implementation');
      return originalListDirectory(request, signal);
    });

    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(listDirectory).toHaveBeenCalled());
    expect(listDirectory).toHaveBeenCalledTimes(1);
    releaseFirstLoad?.();
    await vi.waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(2));
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(listDirectory).toHaveBeenCalledTimes(2);
    expect(listDirectory.mock.calls[0]?.[0].location).toEqual(
      listDirectory.mock.calls[1]?.[0].location,
    );
  });

  it('shows the directory table and loads the mock root directory', async () => {
    mountShell('mock');

    expect(root.textContent).not.toContain('Shell only');

    await vi.waitFor(() => {
      expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2);
      expect(root.textContent).toContain('Documents');
      expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined();
    });
    expect(root.querySelector('.fm-pane-tabs')).not.toBeNull();
    expect(root.querySelector('.fm-breadcrumb')).not.toBeNull();
    expect(root.querySelector('.fm-pane-status')?.textContent).not.toBeNull();
  });

  it('selects a row and opens its directory with Enter', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const documents = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((row) =>
      row.textContent?.includes('Documents'),
    );
    documents?.click();
    m.redraw.sync();
    const activePane = documents?.closest<HTMLElement>('.fm-pane');
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() => expect(directoryRowNamed(activePane, 'report.pdf')).not.toBeUndefined());
    expect(activePane?.querySelector('.fm-cursor-row')?.textContent).toContain('Projects');
    // Landing on a freshly entered directory positions the keyboard cursor only - it must not
    // also select the entry (selecting is a deliberate user action, not a side effect of simply
    // arriving somewhere). Single-selection actions like F3 already act on the cursor entry
    // "regardless of the wider selection" (see the core.view case in global-keydown-handler.ts).
    expect(activePane?.querySelector('.fm-selected-row')).toBeNull();
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    m.redraw.sync();
    expect(directoryRowNamed(activePane, 'report.pdf')?.classList.contains('fm-cursor-row')).toBe(
      true,
    );
  });

  it('keeps the directory-tree sidebar in sync when the active pane navigates by other means (table Enter)', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    await vi.waitFor(() => expect(root.querySelector('.fm-directory-tree')).not.toBeNull());

    const documents = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((rowEl) =>
      rowEl.textContent?.includes('Documents'),
    );
    documents?.click();
    m.redraw.sync();
    documents
      ?.closest<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    // The tree, driven purely by table navigation (not by clicking the tree itself), expands to
    // reveal and select the new active location without the user ever touching the sidebar.
    await vi.waitFor(() => {
      const selected = root.querySelector('.fm-directory-tree .fm-tree-row-selected');
      expect(selected?.textContent).toContain('Documents');
    });
  });

  it('Alt+F10 toggles the directory-tree sidebar, which navigates the active pane on activation', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    expect(root.querySelector('.fm-directory-tree')).toBeNull();
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();

    await vi.waitFor(() => {
      expect(root.querySelector('.fm-directory-tree')).not.toBeNull();
    });
    expect(root.querySelector('.fm-directory-tree-backdrop')).not.toBeNull();
    // The active pane's current location (mock:///) is the tree's root itself here, so only the
    // root row is shown until it is expanded (lazy expansion) - it must be selected, though.
    expect(root.querySelector('.fm-directory-tree .fm-tree-row-selected')).not.toBeNull();
    // Opening the sidebar moves DOM focus straight into it (scheduled via `requestAnimationFrame`,
    // matching the terminal drawer's own focus-on-open pattern), so arrow-key navigation works
    // immediately without an extra click.
    const tree = root.querySelector<HTMLElement>('.fm-directory-tree');
    await vi.waitFor(() => expect(document.activeElement).toBe(tree));

    // The root row has no expand-toggle affordance (it saves horizontal space instead), so
    // expanding it goes through the keyboard, the same way any other node's ArrowRight would.
    tree?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => {
      expect(root.querySelector('.fm-directory-tree')?.textContent).toContain('Documents');
    });

    const documentsRow = [...root.querySelectorAll<HTMLElement>('.fm-tree-row')].find((rowEl) =>
      rowEl.textContent?.includes('Documents'),
    );
    documentsRow?.click();
    m.redraw.sync();

    const activePane = root.querySelector<HTMLElement>('[data-pane-id="left"] > .fm-pane');
    await vi.waitFor(() => expect(activePane?.textContent).toContain('Projects'));

    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-directory-tree')).toBeNull();
    await vi.waitFor(() => expect(document.activeElement).toBe(activePane));

    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    await vi.waitFor(() => expect(root.querySelector('.fm-directory-tree')).not.toBeNull());
    root.querySelector<HTMLElement>('.fm-directory-tree-backdrop')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-directory-tree')).toBeNull();
    await vi.waitFor(() => expect(document.activeElement).toBe(activePane));
  });

  it('leaves the synthetic ".." row unfocused when entering an empty directory', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.textContent).toContain('Empty'));
    const empty = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((row) =>
      row.textContent?.includes('Empty'),
    );
    empty?.click();
    m.redraw.sync();
    const activePane = empty?.closest<HTMLElement>('.fm-pane');
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() => expect(activePane?.textContent).toContain('..'));
    expect(activePane?.querySelector('.fm-cursor-row')).toBeNull();
  });

  it('keeps keyboard focus and the active pane together after Tab', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2));
    const left = root.querySelector<HTMLElement>('[data-pane-id="left"] > .fm-pane');
    left?.focus();

    left?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    m.redraw.sync();

    expect(document.activeElement?.closest('[data-pane-id]')?.getAttribute('data-pane-id')).toBe(
      'right',
    );
    expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe('true');
  });

  it('focuses the active pane when the workspace first appears', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2));
    await vi.waitFor(() => expect(root.textContent).toContain('Projects'));

    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    await vi.waitFor(() => expect(document.activeElement).toBe(activePane));
    for (const parentRow of root.querySelectorAll<HTMLElement>('.fm-directory-row')) {
      if (parentRow.querySelector('.fm-entry-name')?.textContent === '..') {
        expect(parentRow.classList).not.toContain('fm-cursor-row');
      }
    }
  });

  it('restores keyboard focus to the active pane when the window regains focus', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2));
    const left = root.querySelector<HTMLElement>('[data-pane-id="left"] > .fm-pane');
    left?.focus();
    expect(document.activeElement).toBe(left);

    // Simulates alt-tabbing away and back: DOM focus is left wherever the OS/browser happened to
    // put it (here, nothing - the same as a real app losing then regaining window focus).
    (document.activeElement as HTMLElement | null)?.blur();
    expect(document.activeElement).not.toBe(left);

    window.dispatchEvent(new Event('focus'));
    m.redraw.sync();

    expect(document.activeElement).toBe(left);
  });

  it('revalidates open directories when the window regains focus (watcher safety net)', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2));
    await vi.waitFor(() => expect(root.textContent).toContain('Projects'));
    const before = listDirectory.mock.calls.length;

    window.dispatchEvent(new Event('focus'));

    await vi.waitFor(() => expect(listDirectory.mock.calls.length).toBeGreaterThan(before));
  });

  it('End loads every remaining page and moves the cursor to the true last entry', async () => {
    const client = new MockFileManagerClient({ pageSize: 100 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    if (activePane === null) throw new Error('no active pane');

    activePane
      .querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000000'));
    // Only the first page (100 of 1000) should be loaded before pressing End.
    expect(activePane.querySelectorAll('.fm-directory-row').length).toBeLessThan(200);

    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000999'));
    expect(activePane.querySelector('.fm-cursor-row')?.textContent).toContain('generated-0000999');

    // No entry follows the true last one, so ArrowDown must be a no-op.
    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    m.redraw.sync();
    expect(activePane.querySelector('.fm-cursor-row')?.textContent).toContain('generated-0000999');
  });

  it('does not snap the cursor back to the last entry if ArrowUp is pressed while End is still loading pages', async () => {
    // Regression test: End on a directory with unloaded pages kicks off a background
    // `loadAllPages` fetch and only lands the cursor on the true last entry once it resolves. If
    // the user presses ArrowUp in the meantime, that newer action must win — the background
    // resolution must not overwrite it and silently snap the cursor back to the last entry.
    const client = new MockFileManagerClient({ pageSize: 100, latencyMs: 20 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    if (activePane === null) throw new Error('no active pane');

    activePane
      .querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000000'));

    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    // The background load hasn't resolved yet (each page is delayed by `latencyMs`), so the
    // cursor is still wherever it was before End — pressing ArrowUp now moves it from there.
    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
    m.redraw.sync();
    const cursorAfterArrowUp = activePane.querySelector('.fm-cursor-row')?.textContent;
    expect(cursorAfterArrowUp).not.toContain('generated-0000999');

    // Give the background load every chance to resolve (10 pages * 20ms latency) and redraw.
    await new Promise((resolve) => setTimeout(resolve, 500));
    m.redraw.sync();

    expect(activePane.querySelector('.fm-cursor-row')?.textContent).toBe(cursorAfterArrowUp);
    expect(activePane.querySelector('.fm-cursor-row')?.textContent).not.toContain(
      'generated-0000999',
    );
  });

  it('End on a directory large enough to use the responsive background sort still highlights the true last entry', async () => {
    const client = new MockFileManagerClient({ pageSize: 1_000 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    if (activePane === null) throw new Error('no active pane');

    activePane
      .querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/10000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000000'));

    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0009999'), {
      timeout: 10_000,
    });
    await vi.waitFor(
      () =>
        expect(activePane.querySelector('.fm-cursor-row')?.textContent).toContain(
          'generated-0009999',
        ),
      { timeout: 10_000 },
    );

    // No entry follows the true last one, so ArrowDown must be a no-op.
    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    m.redraw.sync();
    expect(activePane.querySelector('.fm-cursor-row')?.textContent).toContain('generated-0009999');
  }, 15_000);

  it('type-to-select still background-loads the rest of the directory even when the prefix already matches a loaded entry', async () => {
    // Regression test for the reported bug: typing a prefix that already matches some entries
    // among the first page (so a selection happens immediately) must still keep searching the
    // rest of the directory in the background, instead of only ever considering the loaded page.
    const client = new MockFileManagerClient({ pageSize: 100 });
    const listDirectorySpy = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    if (activePane === null) throw new Error('no active pane');

    activePane
      .querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000000'));
    // Only the first of 10 pages (1000 entries / 100 per page) has been fetched so far.
    const callsAfterInitialLoad = listDirectorySpy.mock.calls.length;

    // "0" matches "generated-0000000" immediately, among the first (already loaded) page.
    activePane.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true }));
    m.redraw.sync();
    expect(activePane.querySelector('.fm-cursor-row')?.textContent).toContain('generated-0000000');
    expect(activePane.querySelector('.fm-selected-row')).toBeNull();

    // Every remaining page must still be fetched in the background, so entries further in
    // (matching this same prefix, or a later one) are eventually reachable too.
    await vi.waitFor(() =>
      expect(listDirectorySpy.mock.calls.length).toBeGreaterThan(callsAfterInitialLoad),
    );
  });

  it('type-to-select finds an entry only present on an unloaded page by background-loading the rest of the directory', async () => {
    // Regression test: type-to-select used to only search entries loaded so far. Typing a prefix
    // that matches nothing among the first page must background-load every remaining page and
    // retry, exactly like End does for the true last entry.
    const client = new MockFileManagerClient({ pageSize: 100 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    if (activePane === null) throw new Error('no active pane');

    activePane
      .querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000000'));
    // Only the first page (100 of 1000) should be loaded so far.
    expect(activePane.textContent).not.toContain('generated-0000999');

    for (const typed of '0000999') {
      activePane.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    m.redraw.sync();

    await vi.waitFor(() => expect(activePane.textContent).toContain('generated-0000999'));
    await vi.waitFor(() =>
      expect(activePane.querySelector('.fm-cursor-row')?.textContent).toContain(
        'generated-0000999',
      ),
    );
    expect(activePane.querySelector('.fm-selected-row')).toBeNull();
  });

  it('keeps cursor and selection independent while using keyboard selection', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    activePane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    const entryCount = activePane?.querySelectorAll('.fm-directory-row').length ?? 0;
    expect(activePane?.querySelectorAll('.fm-selected-row')).toHaveLength(entryCount);
    const cursorBefore = activePane?.querySelector('.fm-cursor-row')?.textContent;

    // Plain ArrowDown moves the cursor but, per the current selection model, deliberately keeps
    // an existing multi-selection intact rather than collapsing it to the new cursor row alone
    // (see the "Keep an existing multi-selection when navigating without Shift" comment in
    // reduceSelection's moveCursor case) - cursor and selection are independent axes.
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    m.redraw.sync();
    expect(activePane?.querySelectorAll('.fm-selected-row')).toHaveLength(entryCount);
    expect(activePane?.querySelector('.fm-cursor-row')?.textContent).not.toBe(cursorBefore);

    // Space toggles the entry under the cursor (and then advances the cursor, Total Commander
    // parity) - every rendered row stays selected except the one just toggled off. Re-querying
    // the rendered row count after the keypress (rather than reusing `entryCount`) keeps this
    // assertion robust to the cursor's advance changing which rows are virtualized into the DOM.
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    m.redraw.sync();
    const renderedAfterSpace = activePane?.querySelectorAll('.fm-directory-row').length ?? 0;
    expect(activePane?.querySelectorAll('.fm-selected-row')).toHaveLength(renderedAfterSpace - 1);
  });

  it('sorts the loaded page from a column header and reports the active direction', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const nameHeader = activePane?.querySelector<HTMLButtonElement>('[data-column-id="core.name"]');
    expect(nameHeader?.getAttribute('aria-sort')).toBe('ascending');

    nameHeader?.click();

    await vi.waitFor(() => expect(nameHeader?.getAttribute('aria-sort')).toBe('descending'));
  });

  it('re-fetches the first page when sorting a paged directory', async () => {
    const client = new MockFileManagerClient({ pageSize: 100 });
    const originalListDirectory = client.listDirectory.bind(client);
    const listDirectory = vi
      .spyOn(client, 'listDirectory')
      .mockImplementation(async (request, signal) => {
        const snapshot = await originalListDirectory(request, signal);
        if (
          request.location.uri !== 'mock:///large/1000' ||
          request.sort?.[0]?.columnId !== 'core.modified'
        ) {
          return snapshot;
        }
        const template = snapshot.entries[0];
        if (template === undefined) throw new Error('large-directory fixture must not be empty');
        return {
          ...snapshot,
          entries: [
            {
              ...template,
              id: 'external-download',
              location: {
                providerId: 'local',
                uri: 'mock:///large/1000/downloaded-photo.jpg',
              },
              name: 'downloaded-photo.jpg',
              modifiedAt: '2026-09-06T16:00:00Z',
            },
            ...snapshot.entries.slice(1),
          ],
        };
      });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    activePane
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane?.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null || pathInput === undefined) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane?.textContent).toContain('generated-0000000'));
    const callsBeforeSort = listDirectory.mock.calls.length;

    const modifiedHeader = activePane?.querySelector<HTMLButtonElement>(
      '[data-column-id="core.modified"]',
    );
    modifiedHeader?.click();

    await vi.waitFor(() =>
      expect(listDirectory.mock.calls.length).toBeGreaterThan(callsBeforeSort),
    );
    await vi.waitFor(() => expect(modifiedHeader?.getAttribute('aria-sort')).toBe('descending'));
    expect(listDirectory.mock.calls.at(-1)?.[0]).toMatchObject({
      location: { uri: 'mock:///large/1000' },
      sort: [{ columnId: 'core.modified', direction: 'descending' }],
    });
    // Sorting preserves the cursor and viewport; move the virtualized table to the start before
    // asserting that the authoritative first-page result reached the rendered pane.
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
    await vi.waitFor(() =>
      expect(directoryRowNamed(activePane, 'downloaded-photo.jpg')).not.toBeUndefined(),
    );
  });

  it('refreshes an active paged sorted pane when an added-entry delta arrives', async () => {
    const client = new MockFileManagerClient({ pageSize: 100 });
    const originalListDirectory = client.listDirectory.bind(client);
    const downloadedPhoto: EntrySummary = {
      id: 'external-download',
      location: {
        providerId: 'local',
        uri: 'mock:///large/1000/downloaded-photo.jpg',
      },
      name: 'downloaded-photo.jpg',
      kind: 'file',
      size: 42,
      modifiedAt: '2030-09-06T16:00:00Z',
      hidden: false,
      readOnly: false,
      extension: 'jpg',
      mimeType: 'image/jpeg',
      metadataRevision: 1,
    };
    let downloadExists = false;
    const listDirectory = vi
      .spyOn(client, 'listDirectory')
      .mockImplementation(async (request, signal) => {
        const snapshot = await originalListDirectory(request, signal);
        if (
          !downloadExists ||
          request.location.uri !== 'mock:///large/1000' ||
          request.sort?.[0]?.columnId !== 'core.modified' ||
          request.sort[0].direction !== 'descending'
        ) {
          return snapshot;
        }
        return {
          ...snapshot,
          revision: 3,
          entries: [downloadedPhoto, ...snapshot.entries.slice(0, 99)],
        };
      });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    activePane
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane?.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null || pathInput === undefined) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane?.textContent).toContain('generated-0000000'));
    const modifiedHeader = activePane?.querySelector<HTMLButtonElement>(
      '[data-column-id="core.modified"]',
    );
    modifiedHeader?.click();
    await vi.waitFor(() => expect(modifiedHeader?.getAttribute('aria-sort')).toBe('descending'));
    await vi.waitFor(() =>
      expect(
        listDirectory.mock.calls.some(
          ([request]) =>
            request.sort?.[0]?.columnId === 'core.modified' &&
            request.sort[0].direction === 'descending',
        ),
      ).toBe(true),
    );
    const viewport = activePane?.querySelector<HTMLElement>('.fm-directory-viewport');
    viewport?.focus();
    expect(document.activeElement).toBe(viewport);
    listDirectory.mockClear();

    downloadExists = true;
    client.emit({
      eventId: 50,
      timestamp: '2030-09-06T16:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId: 'left',
        delta: { type: 'entriesAdded', revision: 2, entries: [downloadedPhoto] },
      },
    });

    await vi.waitFor(() =>
      expect(listDirectory).toHaveBeenCalledWith(
        expect.objectContaining({
          location: { providerId: 'file', uri: 'mock:///large/1000' },
          sort: [{ columnId: 'core.modified', direction: 'descending' }],
        }),
        expect.any(AbortSignal),
      ),
    );
    await vi.waitFor(() => {
      if (viewport !== null && viewport !== undefined) {
        viewport.scrollTop = 0;
        viewport.dispatchEvent(new Event('scroll'));
        m.redraw.sync();
      }
      expect(directoryRowNamed(activePane, downloadedPhoto.name)).toBeDefined();
    });
    const firstEntryName = [
      ...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row .fm-entry-name [title]') ??
        []),
    ]
      .map((element) => element.getAttribute('title'))
      .find((name) => name !== '..');
    expect(firstEntryName).toBe(downloadedPhoto.name);
  });

  it('keeps a paged reset authoritative when loading the shifted continuation', async () => {
    const client = new MockFileManagerClient({ pageSize: 100 });
    const originalListDirectory = client.listDirectory.bind(client);
    const downloadedPhoto: EntrySummary = {
      id: 'external-reset-download',
      location: {
        providerId: 'local',
        uri: 'mock:///large/1000/downloaded-reset-photo.jpg',
      },
      name: 'downloaded-reset-photo.jpg',
      kind: 'file',
      size: 42,
      modifiedAt: '2030-09-06T16:00:00Z',
      hidden: false,
      readOnly: false,
      extension: 'jpg',
      mimeType: 'image/jpeg',
      metadataRevision: 1,
    };
    let firstSnapshot: DirectorySnapshot | undefined;
    let resetPublished = false;
    const listDirectory = vi
      .spyOn(client, 'listDirectory')
      .mockImplementation(async (request, signal) => {
        const snapshot = await originalListDirectory(request, signal);
        if (
          request.location.uri !== 'mock:///large/1000' ||
          request.sort?.[0]?.columnId !== 'core.modified' ||
          request.sort[0].direction !== 'descending'
        ) {
          return snapshot;
        }
        if (request.continuationToken === undefined) {
          firstSnapshot = snapshot;
          return snapshot;
        }
        if (resetPublished && request.continuationToken === '100') {
          const boundaryEntry = firstSnapshot?.entries[99];
          if (boundaryEntry === undefined) throw new Error('first-page boundary missing');
          return {
            ...snapshot,
            revision: 2,
            entries: [boundaryEntry, ...snapshot.entries.slice(0, 99)],
            totalKnownEntries: 1_001,
            hasMore: true,
            continuationToken: '200',
          };
        }
        return snapshot;
      });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    activePane
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane?.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null || pathInput === undefined) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane?.textContent).toContain('generated-0000000'));
    const modifiedHeader = activePane?.querySelector<HTMLButtonElement>(
      '[data-column-id="core.modified"]',
    );
    modifiedHeader?.click();
    await vi.waitFor(() => expect(modifiedHeader?.getAttribute('aria-sort')).toBe('descending'));
    await vi.waitFor(() => expect(firstSnapshot?.entries).toHaveLength(100));
    const sortedFirstPageCall = listDirectory.mock.calls.findLastIndex(
      ([request]) =>
        request.location.uri === 'mock:///large/1000' &&
        request.continuationToken === undefined &&
        request.sort?.[0]?.columnId === 'core.modified' &&
        request.sort[0].direction === 'descending',
    );
    const sortedFirstPageResult = listDirectory.mock.results[sortedFirstPageCall]?.value;
    if (sortedFirstPageResult !== undefined) await sortedFirstPageResult;
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();
    const resetBase = firstSnapshot;
    const boundaryName = resetBase?.entries[99]?.name;
    if (resetBase === undefined || boundaryName === undefined) {
      throw new Error('sorted first page missing');
    }

    resetPublished = true;
    client.emit({
      eventId: 51,
      timestamp: '2030-09-06T16:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId: 'left',
        delta: {
          type: 'reset',
          snapshot: {
            ...resetBase,
            requestId: 'watched-reset',
            revision: 2,
            entries: [downloadedPhoto, ...resetBase.entries.slice(0, 99)],
            totalKnownEntries: 1_001,
            hasMore: true,
            continuationToken: '100',
          },
        },
      },
    });
    const viewport = activePane?.querySelector<HTMLElement>('.fm-directory-viewport');
    if (viewport === null || viewport === undefined) throw new Error('directory viewport missing');
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(directoryRowNamed(activePane, downloadedPhoto.name)?.classList).toContain(
        'fm-cursor-row',
      ),
    );
    Object.defineProperties(viewport, {
      clientHeight: { value: 100, configurable: true },
      scrollHeight: { value: 2_000, configurable: true },
      scrollTop: { value: 1_900, writable: true, configurable: true },
    });
    viewport.dispatchEvent(new Event('scroll'));

    await vi.waitFor(() =>
      expect(
        listDirectory.mock.calls.some(
          ([request]) =>
            request.location.uri === 'mock:///large/1000' && request.continuationToken === '100',
        ),
      ).toBe(true),
    );
    await vi.waitFor(() => {
      activePane?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true }),
      );
      m.redraw.sync();
      // All 200 real rows must have distinct IDs; the `..` row is never selected.
      expect(activePane?.querySelector('.fm-pane-status')?.textContent).toContain('200 selected');
    });

    viewport.scrollTop = 0;
    viewport.dispatchEvent(new Event('scroll'));
    await vi.waitFor(() =>
      expect(directoryRowNamed(activePane, downloadedPhoto.name)).toBeDefined(),
    );
    for (const typed of boundaryName.slice(-7)) {
      activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(directoryRowNamed(activePane, boundaryName)?.classList).toContain('fm-cursor-row'),
    );
  });

  it('keeps a later-page cursor when a large directory is reset with only its first page', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    activePane
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane?.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === null || pathInput === undefined) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane?.textContent).toContain('generated-0000000'));
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    const cursorName = () =>
      activePane?.querySelector('.fm-cursor-row .fm-entry-name [title]')?.getAttribute('title');
    await vi.waitFor(() => expect(cursorName()).toMatch(/^generated-0000999/));
    const lastName = cursorName();
    const firstPage = await client.listDirectory({
      workspaceId: (await client.startWorkspace()).id,
      requestId: 'large-reset',
      paneId: 'left',
      location: { providerId: 'mock', uri: 'mock:///large/1000' },
    });
    expect(firstPage.hasMore).toBe(true);
    listDirectory.mockClear();

    client.emit({
      eventId: 60,
      timestamp: '2030-09-06T16:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId: 'left',
        delta: {
          type: 'reset',
          snapshot: { ...firstPage, requestId: 'watched-large-reset', revision: 50 },
        },
      },
    });

    await vi.waitFor(() =>
      expect(
        listDirectory.mock.calls.some(([request]) => request.continuationToken !== undefined),
      ).toBe(true),
    );
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();
    expect(cursorName()).toBe(lastName);
  });

  it('re-fetches the directory after applying a keyboard sort shortcut', async () => {
    const client = new MockFileManagerClient();
    const originalListActions = client.listActions.bind(client);
    vi.spyOn(client, 'listActions').mockImplementation(async (...args) => [
      ...(await originalListActions(...args)),
      {
        id: 'core.sortByDate',
        title: 'Sort by Date',
        category: 'navigation',
        defaultShortcuts: [{ key: 'F5', ctrl: true }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
    ]);
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    listDirectory.mockClear();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F5', ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() =>
      expect(listDirectory).toHaveBeenCalledWith(
        expect.objectContaining({
          sort: [{ columnId: 'core.modified', direction: 'ascending' }],
        }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('restores the cursor when an atomic save replaces the last file with a new entry ID', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());
    const workspace = await client.startWorkspace();
    const paneId = workspace.activePaneId;
    const tab = workspace.panesById[paneId]?.tabsById[workspace.panesById[paneId]?.activeTabId];
    if (tab === undefined) throw new Error('active tab missing');
    const snapshot = await client.listDirectory({
      workspaceId: workspace.id,
      requestId: 'atomic-save-cursor',
      paneId,
      location: tab.location,
    });
    const pane = root.querySelector<HTMLElement>('.fm-workspace-pane[data-active="true"]');
    const lastRow = [...(pane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].at(-1);
    const name = lastRow?.querySelector('.fm-entry-name [title]')?.getAttribute('title');
    const original = snapshot.entries.find((entry) => entry.name === name);
    if (original === undefined || lastRow === undefined) throw new Error('last file missing');
    lastRow.click();
    m.redraw.sync();
    expect(directoryRowNamed(pane, original.name)?.classList.contains('fm-cursor-row')).toBe(true);

    client.emit({
      eventId: 100,
      timestamp: '2030-09-06T16:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            requestId: 'save-removed',
            revision: snapshot.revision + 1,
            entries: snapshot.entries.filter((entry) => entry.id !== original.id),
          },
        },
      },
    });
    await vi.waitFor(() => expect(directoryRowNamed(pane, original.name)).toBeUndefined());

    const replacement = { ...original, id: `${original.id}-saved` };
    client.emit({
      eventId: 101,
      timestamp: '2030-09-06T16:00:01Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            requestId: 'save-replaced',
            revision: snapshot.revision + 2,
            entries: snapshot.entries.map((entry) =>
              entry.id === original.id ? replacement : entry,
            ),
          },
        },
      },
    });
    await vi.waitFor(() =>
      expect(directoryRowNamed(pane, original.name)?.classList.contains('fm-cursor-row')).toBe(
        true,
      ),
    );

    client.emit({
      eventId: 102,
      timestamp: '2030-09-06T16:00:02Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            requestId: 'save-replaced-in-one-reset',
            revision: snapshot.revision + 3,
            entries: snapshot.entries.map((entry) =>
              entry.id === original.id ? { ...original, id: `${original.id}-saved-again` } : entry,
            ),
          },
        },
      },
    });
    await vi.waitFor(() =>
      expect(directoryRowNamed(pane, original.name)?.classList.contains('fm-cursor-row')).toBe(
        true,
      ),
    );
  });

  it('does not restore a replaced file after the user chooses the fallback cursor', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());
    const workspace = await client.startWorkspace();
    const paneId = workspace.activePaneId;
    const tab = workspace.panesById[paneId]?.tabsById[workspace.panesById[paneId]?.activeTabId];
    if (tab === undefined) throw new Error('active tab missing');
    const snapshot = await client.listDirectory({
      workspaceId: workspace.id,
      requestId: 'save-user-movement',
      paneId,
      location: tab.location,
    });
    const pane = root.querySelector<HTMLElement>('.fm-workspace-pane[data-active="true"]');
    const lastRow = [...(pane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].at(-1);
    const name = lastRow?.querySelector('.fm-entry-name [title]')?.getAttribute('title');
    const original = snapshot.entries.find((entry) => entry.name === name);
    if (original === undefined || lastRow === undefined) throw new Error('last file missing');
    lastRow.click();
    m.redraw.sync();
    client.emit({
      eventId: 100,
      timestamp: '2030-09-06T16:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            requestId: 'removed-before-user-movement',
            revision: snapshot.revision + 1,
            entries: snapshot.entries.filter((entry) => entry.id !== original.id),
          },
        },
      },
    });
    await vi.waitFor(() => expect(directoryRowNamed(pane, original.name)).toBeUndefined());
    const fallback = pane?.querySelector<HTMLElement>('.fm-directory-row.fm-cursor-row');
    expect(fallback).toBeDefined();
    const fallbackName = fallback?.querySelector('.fm-entry-name [title]')?.getAttribute('title');
    if (fallbackName === null || fallbackName === undefined) throw new Error('fallback missing');
    fallback?.click();
    m.redraw.sync();
    client.emit({
      eventId: 101,
      timestamp: '2030-09-06T16:00:01Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            requestId: 'replaced-after-user-movement',
            revision: snapshot.revision + 2,
            entries: snapshot.entries.map((entry) =>
              entry.id === original.id ? { ...original, id: `${original.id}-saved` } : entry,
            ),
          },
        },
      },
    });
    await vi.waitFor(() => expect(directoryRowNamed(pane, original.name)).toBeDefined());
    expect(directoryRowNamed(pane, fallbackName)?.classList.contains('fm-cursor-row')).toBe(true);
    expect(directoryRowNamed(pane, original.name)?.classList.contains('fm-cursor-row')).toBe(false);
  });

  it('opens SVGO as a switchable opposite-pane tab and closes it with Cmd+W', async () => {
    const client = new MockFileManagerClient();
    const capabilities = client.getRuntimeCapabilities.bind(client);
    vi.spyOn(client, 'getRuntimeCapabilities').mockImplementation(async () => ({
      ...(await capabilities()),
      platform: 'macos',
      runtime: 'tauri',
    }));
    const originalActions = client.listActions.bind(client);
    const originalPlugins = client.listPlugins.bind(client);
    vi.spyOn(client, 'listActions').mockImplementation(async (...args) => [
      ...(await originalActions(...args)),
      {
        id: 'example.txt-editor.open',
        title: 'Edit in plugin',
        category: 'plugin',
        defaultShortcuts: [{ key: 'F4', meta: true, shift: true }],
        contextRequirements: { featureAvailable: true },
        source: { kind: 'plugin', pluginId: 'example.txt-editor' },
      },
    ]);
    vi.spyOn(client, 'listPlugins').mockImplementation(async (...args) => [
      ...(await originalPlugins(...args)),
      {
        id: 'example.txt-editor',
        name: 'SVGO',
        version: '1',
        description: '',
        enabled: true,
        spaPanel: { actionId: 'example.txt-editor.open', extensions: ['txt'] },
      },
    ]);
    const open = vi.spyOn(client, 'openPluginPanel').mockResolvedValue('plugin-spa-test');
    vi.spyOn(client, 'updatePluginPanelBounds').mockResolvedValue();
    const visible = vi.spyOn(client, 'setPluginPanelVisible').mockResolvedValue();
    const close = vi.spyOn(client, 'closePluginPanel').mockResolvedValue();
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).toBeDefined());
    const source = directoryRowNamed(root, '日本語.txt')?.closest('.fm-workspace-pane');
    const opposite = [...root.querySelectorAll('.fm-workspace-pane')].find(
      (pane) => pane !== source,
    );
    directoryRowNamed(source, '日本語.txt')?.click();
    m.redraw.sync();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F4', metaKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(opposite?.querySelector('.fm-plugin-panel-host')).not.toBeNull());
    const tabs = opposite?.querySelectorAll<HTMLElement>('.fm-pane-tab');
    expect(tabs).toHaveLength(2);
    const pluginTab = [...(tabs ?? [])].find((tab) =>
      tab.textContent?.includes('SVGO: 日本語.txt'),
    );
    const listingTab = [...(tabs ?? [])].find((tab) => tab !== pluginTab);
    expect(pluginTab).toBeDefined();
    expect(pluginTab?.getAttribute('aria-selected')).toBe('true');
    expect(opposite?.getAttribute('data-active')).toBe('true');
    expect(source?.querySelector('.fm-plugin-panel-host')).toBeNull();
    expect(directoryRowNamed(source, '日本語.txt')).toBeDefined();

    const surface = opposite?.querySelector<HTMLElement>('.fm-plugin-panel-surface');
    if (surface === undefined || surface === null) throw new Error('plugin surface missing');
    if (source instanceof HTMLElement)
      source.getBoundingClientRect = () =>
        ({ left: 0, right: 640, top: 0, bottom: 480, width: 640, height: 480 }) as DOMRect;
    surface.getBoundingClientRect = () =>
      ({ left: 640, right: 960, top: 80, bottom: 480, width: 320, height: 400 }) as DOMRect;
    window.dispatchEvent(new Event('resize'));
    await vi.waitFor(() => expect(open).toHaveBeenCalledOnce());

    directoryRowNamed(source, '日本語.txt')?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, clientX: 530, clientY: 150 }),
    );
    m.redraw.sync();
    const contextMenu = root.querySelector<HTMLElement>('.fm-context-menu');
    if (contextMenu === null) throw new Error('directory context menu missing');
    contextMenu.getBoundingClientRect = () =>
      ({
        left: Number.parseFloat(contextMenu.style.left),
        right: Number.parseFloat(contextMenu.style.left) + 190,
        top: 150,
        bottom: 300,
        width: 190,
        height: 150,
      }) as DOMRect;
    m.redraw.sync();
    expect(contextMenu.style.left).toBe('442px');
    expect(visible).not.toHaveBeenCalledWith('plugin-spa-test', false);
    expect(contextMenu.querySelector<HTMLButtonElement>('.fm-context-menu-item')).not.toBeNull();
    contextMenu.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(visible).not.toHaveBeenCalledWith('plugin-spa-test', false);
    expect(close).not.toHaveBeenCalled();

    listingTab?.click();
    await vi.waitFor(() =>
      expect(opposite?.querySelector('.fm-pane-tab[aria-selected="true"]')?.textContent).toContain(
        'Documents',
      ),
    );
    expect(close).not.toHaveBeenCalled();
    expect(opposite?.querySelector('.fm-plugin-panel-host')?.getAttribute('data-visible')).toBe(
      'false',
    );
    await vi.waitFor(() => expect(visible).toHaveBeenCalledWith('plugin-spa-test', false));
    expect(close).not.toHaveBeenCalled();
    expect(opposite?.querySelector('.fm-plugin-panel-host')).not.toBeNull();
    [...(opposite?.querySelectorAll<HTMLButtonElement>('.fm-pane-tab') ?? [])]
      .find((tab) => tab.textContent?.includes('SVGO: 日本語.txt'))
      ?.click();
    await vi.waitFor(() => expect(visible).toHaveBeenCalledWith('plugin-spa-test', true));
    if (opposite instanceof HTMLElement) opposite.focus();
    await vi.waitFor(() => expect(opposite?.getAttribute('data-active')).toBe('true'));
    expect(open).toHaveBeenCalledOnce();

    window.dispatchEvent(
      new CustomEvent('procyon:plugin-panel-close-requested', {
        detail: { label: 'plugin-spa-another-window' },
      }),
    );
    expect(close).not.toHaveBeenCalled();
    listingTab?.click();
    await vi.waitFor(() =>
      expect(opposite?.querySelector('.fm-plugin-panel-host')?.getAttribute('data-visible')).toBe(
        'false',
      ),
    );
    window.dispatchEvent(
      new CustomEvent('procyon:plugin-panel-close-requested', {
        detail: { label: 'plugin-spa-test' },
      }),
    );
    expect(close).not.toHaveBeenCalled();
    pluginTab?.click();
    await vi.waitFor(() => expect(visible).toHaveBeenLastCalledWith('plugin-spa-test', true));
    window.dispatchEvent(
      new CustomEvent('procyon:plugin-panel-close-requested', {
        detail: { label: 'plugin-spa-test' },
      }),
    );
    await vi.waitFor(() => expect(close).toHaveBeenCalledWith('plugin-spa-test'));
    await vi.waitFor(() => expect(opposite?.querySelectorAll('.fm-pane-tab')).toHaveLength(1));
    expect(opposite?.querySelector('.fm-plugin-panel-host')).toBeNull();
    window.dispatchEvent(
      new CustomEvent('procyon:plugin-panel-close-requested', {
        detail: { label: 'plugin-spa-test' },
      }),
    );
    expect(close).toHaveBeenCalledOnce();

    directoryRowNamed(source, '日本語.txt')?.click();
    await vi.waitFor(() => expect(source?.getAttribute('data-active')).toBe('true'));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F4', metaKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(opposite?.querySelector('.fm-plugin-panel-surface')).not.toBeNull(),
    );
    const reopenedSurface = opposite?.querySelector<HTMLElement>('.fm-plugin-panel-surface');
    if (reopenedSurface === undefined || reopenedSurface === null)
      throw new Error('reopened plugin surface missing');
    reopenedSurface.getBoundingClientRect = () =>
      ({ left: 260, top: 80, width: 320, height: 400 }) as DOMRect;
    window.dispatchEvent(new Event('resize'));
    await vi.waitFor(() => expect(open).toHaveBeenCalledTimes(2));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'w', metaKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(close).toHaveBeenCalledTimes(2));
    await vi.waitFor(() => expect(opposite?.querySelectorAll('.fm-pane-tab')).toHaveLength(1));
    expect(opposite?.querySelector('.fm-plugin-panel-host')).toBeNull();

    directoryRowNamed(source, '日本語.txt')?.click();
    await vi.waitFor(() => expect(source?.getAttribute('data-active')).toBe('true'));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F4', metaKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(opposite?.querySelector('.fm-plugin-panel-surface')).not.toBeNull(),
    );
    const lastSurface = opposite?.querySelector<HTMLElement>('.fm-plugin-panel-surface');
    if (lastSurface === undefined || lastSurface === null)
      throw new Error('reopened plugin surface missing');
    lastSurface.getBoundingClientRect = () =>
      ({ left: 260, top: 80, width: 320, height: 400 }) as DOMRect;
    window.dispatchEvent(new Event('resize'));
    await vi.waitFor(() => expect(open).toHaveBeenCalledTimes(3));
    opposite
      ?.querySelector<HTMLElement>('.fm-pane-tab[aria-selected="true"] .fm-pane-tab-close')
      ?.click();
    await vi.waitFor(() => expect(close).toHaveBeenCalledTimes(3));
    await vi.waitFor(() => expect(opposite?.querySelectorAll('.fm-pane-tab')).toHaveLength(1));
  });

  it('shows a parent row outside the root and opens it with Enter', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const documents = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((row) =>
      row.textContent?.includes('Documents'),
    );
    documents?.click();
    m.redraw.sync();
    const activePane = documents?.closest<HTMLElement>('.fm-pane');
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() =>
      expect(activePane?.querySelector('.fm-directory-row')?.textContent).toContain('..'),
    );
    activePane?.querySelector<HTMLElement>('.fm-directory-row')?.click();
    m.redraw.sync();
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() => expect(directoryRowNamed(activePane, 'report.pdf')).toBeUndefined());
    expect(activePane?.textContent).toContain('Documents');
    expect(activePane?.querySelector('.fm-directory-row')?.textContent).not.toContain('..');
    // Navigating back up must position the keyboard cursor on the child directory just exited,
    // but not also select it - landing somewhere is not a selection action.
    expect(activePane?.querySelector('.fm-cursor-row')?.textContent).toContain('Documents');
    expect(activePane?.querySelector('.fm-selected-row')).toBeNull();
  });

  it('composes the complete main-window workspace regions', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2));
    expect(root.querySelector('.fm-app-bar')).toBeNull();
    const toolbar = root.querySelector('.fm-workspace-toolbar');
    expect(toolbar).not.toBeNull();
    expect(root.querySelector('.fm-navigation-controls')).not.toBeNull();
    expect(toolbar?.querySelectorAll('.fm-toolbar-separator')).toHaveLength(5);
    expect(toolbar?.querySelector('.fm-search-controls')).not.toBeNull();
    expect(toolbar?.querySelector('.fm-toolbar-spacer')).not.toBeNull();
    expect(
      toolbar
        ?.querySelector('.fm-command-palette-trigger')
        ?.compareDocumentPosition(toolbar.querySelector('.fm-toolbar-spacer') as Node),
    ).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(
      toolbar
        ?.querySelector('.fm-toolbar-spacer')
        ?.compareDocumentPosition(toolbar.querySelector('.fm-settings-button') as Node),
    ).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(toolbar?.querySelector('.fm-toolbar-tools-button')).toBeNull();
    expect(toolbar?.querySelector('.fm-knowledge-search-trigger')).not.toBeNull();
    expect(toolbar?.querySelector('.fm-diagnostics-button')).toBeNull();
    expect(
      toolbar?.querySelector('.fm-command-palette-trigger')?.closest<HTMLElement>('.fm-tooltip')
        ?.dataset.tooltip,
    ).toMatch(/Command palette \((?:Ctrl|Cmd)\+P\)/);
    expect(
      toolbar?.querySelector('.fm-settings-button')?.closest<HTMLElement>('.fm-tooltip')?.dataset
        .tooltip,
    ).toMatch(/Open settings \((?:Ctrl|Cmd)\+,\)/);
    expect(root.querySelector('.fm-operation-centre')).toBeNull();
    expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F5 Copy');
    expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F6 Move');
  });

  it('collects a file and opens the basket as a grouped directory tab', async () => {
    const client = new MockFileManagerClient();
    const getEntryMetadata = vi.spyOn(client, 'getEntryMetadata');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).toBeDefined());

    directoryRowNamed(root, 'Documents')?.click();
    (await toolbarButton('Add selection to basket')).click();
    (await toolbarButton('Open collection basket')).click();

    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).toBeDefined());
    expect(root.querySelector('.fm-basket-list')).toBeNull();
    expect(root.querySelector('.fm-basket-actions')).toBeNull();
    expect(root.querySelector('input[aria-label="Select Documents"]')).toBeNull();
    expect(root.querySelectorAll('.fm-pane-tab').length).toBeGreaterThanOrEqual(2);
    await vi.waitFor(() => expect(getEntryMetadata).toHaveBeenCalled());
    expect(
      Array.from({ length: localStorage.length }, (_, index) => localStorage.key(index)).some(
        (key) => key?.startsWith('procyon.basket.'),
      ),
    ).toBe(true);
  });

  it('rechecks a reopened basket with valid, independent listing IDs for each parent', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = client.listDirectory.bind(client);
    const listingIds = new Map<string, string>();
    const failures: string[] = [];
    let refreshed = 0;
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      if (request.paneId === 'left' || request.paneId === 'right') {
        return listDirectory(request, signal);
      }
      if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(request.paneId)) {
        failures.push('invalid pane UUID');
        throw 'invalid args `request` for command `list_directory`: invalid UUID';
      }
      const previousParent = listingIds.get(request.paneId);
      if (request.continuationToken !== undefined && previousParent === undefined) {
        failures.push('listing ID changed during pagination');
      }
      if (previousParent !== undefined && previousParent !== request.location.uri) {
        failures.push('listing ID shared between parents');
      }
      listingIds.set(request.paneId, request.location.uri);
      const { continuationToken, ...firstPageRequest } = request;
      const snapshot = await listDirectory(firstPageRequest, signal);
      if (continuationToken === undefined) {
        return {
          ...snapshot,
          entries: snapshot.entries.slice(0, 1),
          hasMore: true,
          continuationToken: 'next',
        };
      }
      refreshed++;
      return { ...snapshot, entries: snapshot.entries.slice(1), hasMore: false };
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());
    for (const name of ['.env', 'report.pdf']) {
      directoryRowNamed(root, name)?.click();
      (await toolbarButton('Add selection to basket')).click();
    }
    for (let attempt = 0; attempt < 2; attempt++) {
      (await toolbarButton('Open collection basket')).click();
      await vi.waitFor(() =>
        expect(refreshed + failures.length).toBeGreaterThanOrEqual((attempt + 1) * 2),
      );
      expect(failures).toEqual([]);
      expect(document.querySelector('.toast')?.textContent ?? '').not.toContain(
        'Could not check basket items',
      );
      (await toolbarButton('Close collection basket')).click();
      await toolbarButton('Open collection basket');
    }
    expect(new Set(listingIds.values()).size).toBe(2);
  });

  it('opens an empty basket without listing the current folder and closes it on a second click', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());
    const basketTabCount = () =>
      [...root.querySelectorAll<HTMLElement>('.fm-pane-tab')].filter((tab) =>
        tab.textContent?.includes('Collection basket'),
      ).length;

    directoryRowNamed(root, 'Documents')?.dispatchEvent(
      new MouseEvent('dblclick', { bubbles: true }),
    );
    await vi.waitFor(() => expect(directoryRowNamed(root, '..')).toBeDefined());
    directoryRowNamed(root, '..')?.click();

    (await toolbarButton('Open collection basket')).click();
    await vi.waitFor(() => expect(basketTabCount()).toBe(1));
    await new Promise((resolve) => setTimeout(resolve, 50));
    m.redraw.sync();
    const basketPane = [...root.querySelectorAll<HTMLElement>('.fm-pane')].find((pane) =>
      pane
        .querySelector('.fm-pane-tab.active, .fm-pane-tab[aria-selected="true"]')
        ?.textContent?.includes('Collection basket'),
    );
    expect(basketPane).toBeDefined();
    expect(basketPane?.querySelectorAll('.fm-directory-row').length).toBe(0);
    expect(basketPane?.querySelector('.fm-breadcrumb')?.textContent).toBe('Collection basket');

    const button = await toolbarButton('Close collection basket');
    expect(button.getAttribute('aria-pressed')).toBe('true');
    button.click();
    await vi.waitFor(() => expect(basketTabCount()).toBe(0));
    expect((await toolbarButton('Open collection basket')).getAttribute('aria-pressed')).toBe(
      'false',
    );
  });

  it.each(['empty', 'before-open', 'after-open'])(
    'moves Tab focus into and out of the opposite basket pane (collection: %s)',
    async (collection) => {
      mountShell('mock');
      await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).toBeDefined());
      async function collectFiles() {
        directoryRowNamed(root, 'Documents')?.click();
        (await toolbarButton('Add selection to basket')).click();
        directoryRowNamed(root, '.env')?.click();
        (await toolbarButton('Add selection to basket')).click();
      }
      if (collection === 'before-open') await collectFiles();
      const left = root.querySelector<HTMLElement>('[data-pane-id="left"] > .fm-pane');
      const right = root.querySelector<HTMLElement>('[data-pane-id="right"] > .fm-pane');
      right?.focus();
      await vi.waitFor(() =>
        expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe(
          'true',
        ),
      );
      (await toolbarButton('Open collection basket')).click();
      await vi.waitFor(() =>
        expect(right?.querySelector('.fm-breadcrumb')?.textContent).toBe('Collection basket'),
      );
      left?.focus();
      await vi.waitFor(() =>
        expect(root.querySelector('[data-pane-id="left"]')?.getAttribute('data-active')).toBe(
          'true',
        ),
      );
      if (collection === 'after-open') await collectFiles();
      if (collection !== 'empty') {
        await vi.waitFor(() =>
          expect(
            right?.querySelectorAll('.fm-directory-row:not(.fm-directory-group-row)'),
          ).toHaveLength(2),
        );
      }

      left?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }),
      );
      m.redraw.sync();
      expect(document.activeElement).toBe(right);
      await vi.waitFor(() =>
        expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe(
          'true',
        ),
      );
      if (collection !== 'empty') {
        expect(right?.querySelector('.fm-cursor-row .fm-entry-name')?.textContent).toBe(
          'Documents',
        );
        right?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
        m.redraw.sync();
        expect(right?.querySelector('.fm-cursor-row .fm-entry-name')?.textContent).toBe('.env');
      }

      right?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }),
      );
      m.redraw.sync();
      expect(document.activeElement).toBe(left);
      await vi.waitFor(() =>
        expect(root.querySelector('[data-pane-id="left"]')?.getAttribute('data-active')).toBe(
          'true',
        ),
      );
      left?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }),
      );
      m.redraw.sync();
      expect(document.activeElement).toBe(right);
      if (collection !== 'empty') {
        expect(right?.querySelector('.fm-cursor-row .fm-entry-name')?.textContent).toBe('.env');
      }
    },
  );

  it('uses F5 to collect from the directory pane while a basket tab is visible', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());

    (await toolbarButton('Open collection basket')).click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F5 Copy'),
    );
    [...root.querySelectorAll<HTMLElement>('.fm-pane-tab')]
      .find((tab) => tab.textContent?.includes('Mock files'))
      ?.click();
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());
    directoryRowNamed(root, 'report.pdf')?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true }));
    [...root.querySelectorAll<HTMLElement>('.fm-pane-tab')]
      .find((tab) => tab.textContent?.includes('Collection basket'))
      ?.click();

    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());
    expect(startOperation).not.toHaveBeenCalled();
  });

  it.each(['Backspace', 'Delete'])(
    'removes basket entries with %s without deleting files from disk',
    async (key) => {
      const client = new MockFileManagerClient();
      const startOperation = vi.spyOn(client, 'startOperation');
      m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
      await vi.waitFor(() => expect(directoryRowNamed(root, '.env')).toBeDefined());
      directoryRowNamed(root, '.env')?.click();
      (await toolbarButton('Add selection to basket')).click();
      (await toolbarButton('Open collection basket')).click();
      await vi.waitFor(() =>
        expect(
          [...root.querySelectorAll<HTMLElement>('.fm-pane-tab')].some((tab) =>
            tab.textContent?.includes('Collection basket'),
          ),
        ).toBe(true),
      );
      [...root.querySelectorAll<HTMLElement>('.fm-pane-tab')]
        .find((tab) => tab.textContent?.includes('Collection basket'))
        ?.click();
      await vi.waitFor(() => expect(directoryRowNamed(root, '.env')).toBeDefined());

      const basketPane = [...root.querySelectorAll<HTMLElement>('.fm-pane')].find(
        (pane) => pane.querySelector('.fm-breadcrumb')?.textContent === 'Collection basket',
      );
      expect(basketPane).toBeDefined();
      const otherPane = [...root.querySelectorAll<HTMLElement>('.fm-pane')].find(
        (pane) => pane !== basketPane,
      );
      otherPane?.focus();
      otherPane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true }));
      m.redraw.sync();
      expect(directoryRowNamed(basketPane, '.env')).toBeDefined();
      basketPane?.focus();
      basketPane?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));

      await vi.waitFor(() => {
        const basketKey = Array.from({ length: localStorage.length }, (_, index) =>
          localStorage.key(index),
        ).find((key): key is string => key?.startsWith('procyon.basket.') === true);
        const persistedItems =
          basketKey === undefined
            ? []
            : (JSON.parse(localStorage.getItem(basketKey) ?? '{}').items ?? []);
        expect(persistedItems).toHaveLength(0);
      });
      expect(startOperation).not.toHaveBeenCalled();
    },
  );

  it.each(['Backspace', 'Delete'])(
    'keeps the basket cursor on a displayed neighbour after %s',
    async (key) => {
      mountShell('mock');
      await vi.waitFor(() => expect(directoryRowNamed(root, 'Unreadable')).toBeDefined());
      for (const name of ['Empty', 'Applications', 'Unreadable', 'Documents']) {
        directoryRowNamed(root, name)?.click();
        (await toolbarButton('Add selection to basket')).click();
      }
      (await toolbarButton('Open collection basket')).click();
      await vi.waitFor(() =>
        expect(root.querySelector('.fm-breadcrumb')?.textContent).toBe('Collection basket'),
      );
      const pane = root.querySelector<HTMLElement>('.fm-pane');
      const cursorName = () => pane?.querySelector('.fm-cursor-row .fm-entry-name')?.textContent;
      for (const [removed, expected] of [
        ['Empty', 'Documents'],
        ['Unreadable', 'Documents'],
        ['Applications', 'Documents'],
      ] as const) {
        directoryRowNamed(pane, removed)?.click();
        pane?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
        m.redraw.sync();
        expect(directoryRowNamed(pane, removed)).toBeUndefined();
        expect(cursorName()).toBe(expected);
      }
    },
  );

  it('keeps every function-key action available in the compact command grid', async () => {
    mountShell('mock');

    await vi.waitFor(() => expect(root.querySelectorAll('.fm-workspace-pane')).toHaveLength(2));
    expect(
      [...root.querySelectorAll('.fm-function-key-list .fm-function-key')].map((button) =>
        button.textContent?.trim(),
      ),
    ).toEqual([
      'F1 Help',
      'F2 Rename',
      'F3 View',
      'F4 Edit',
      'F5 Copy',
      'F6 Move',
      'F7 New folder',
      'F8 Delete',
    ]);
    const keys = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-function-key-list .fm-function-key'),
    ];
    expect(keys).toHaveLength(8);
    expect(keys.every((key) => key instanceof HTMLButtonElement && key.type === 'button')).toBe(
      true,
    );
    expect(keys[0]?.tabIndex).toBe(0);
    expect(keys[0]?.disabled).toBe(false);
  });

  it('toggles and persists the hidden operation centre from the toolbar and Alt+Z', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const workspaceId = (await client.listWorkspaces())[0]?.id;
    if (workspaceId === undefined) throw new Error('no active workspace');

    expect(
      root
        .querySelector<HTMLButtonElement>('.fm-operation-centre-button')
        ?.getAttribute('aria-pressed'),
    ).toBe('false');

    await openOperationCentre();
    expect(root.querySelector('.fm-operation-centre')?.textContent).toContain(
      'No operations to show.',
    );
    await vi.waitFor(async () =>
      expect((await client.getWorkspace(workspaceId)).operationCentre.visible).toBe(true),
    );

    root.querySelector<HTMLButtonElement>('.fm-operation-centre-close')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-operation-centre')).toBeNull());
    await vi.waitFor(async () =>
      expect((await client.getWorkspace(workspaceId)).operationCentre.visible).toBe(false),
    );

    await openOperationCentre();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'z', altKey: true, bubbles: true, cancelable: true }),
    );
    await vi.waitFor(() =>
      expect(
        root
          .querySelector<HTMLButtonElement>('.fm-operation-centre-button')
          ?.getAttribute('aria-pressed'),
      ).toBe('false'),
    );
    await vi.waitFor(async () =>
      expect((await client.getWorkspace(workspaceId)).operationCentre.visible).toBe(false),
    );
  });

  it('keeps the operation centre closed for long-running jobs and pulses the activity icon', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const raf = vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((callback) => {
      callback(0);
      return 1;
    });

    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const createdAt = new Date(Date.now()).toISOString();

    try {
      client.emit({
        eventId: 500,
        timestamp: createdAt,
        payload: {
          type: 'operation.created',
          operation: {
            id: 'long-copy',
            kind: 'copy',
            state: 'running',
            sources: [],
            progress: { completedItems: 1, totalItems: 4, completedBytes: 25, totalBytes: 100 },
            conflictPolicy: 'ask',
            createdAt,
          },
        },
      });

      await vi.advanceTimersByTimeAsync(10_000);
      m.redraw.sync();
      expect(root.querySelector('.fm-operation-centre')).toBeNull();
      const centreButton = root.querySelector<HTMLButtonElement>('.fm-operation-centre-button');
      expect(centreButton?.classList.contains('fm-operations-busy')).toBe(false);
      expect(centreButton?.getAttribute('style')).toBeNull();
      const activity = root.querySelector<HTMLButtonElement>('.fm-activity-count');
      expect(activity?.classList.contains('fm-activity-busy')).toBe(true);
      expect(activity?.getAttribute('style')).toBeNull();
      expect(activity?.getAttribute('aria-label')).toBe('1 background activity: Copy');
      expect(activity?.getAttribute('title')).toBe('1 background activity: Copy');
    } finally {
      vi.useRealTimers();
      raf.mockRestore();
    }
  });

  it('shows semantic indexing beside file activity and clears it on completion', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    client.emit({
      eventId: 801,
      timestamp: new Date().toISOString(),
      payload: {
        type: 'semantic.ingestionProgress',
        jobId: 'root:one',
        stage: 'reconciling',
        completed: 1,
        total: 0,
        errors: 0,
      },
    });
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-activity-count')?.textContent).toBe('1'),
    );
    expect(root.querySelector('.fm-activity-count .fm-icon-activity')).not.toBeNull();
    expect(root.querySelector('.fm-activity-count')?.getAttribute('title')).toBe(
      '1 background activity: Updating semantic index',
    );
    expect(root.querySelector('.fm-activity-count')?.classList.contains('fm-activity-busy')).toBe(
      true,
    );
    const lastSeparator = [...root.querySelectorAll('.fm-toolbar-separator')].at(-1);
    const settingsButton = root.querySelector('.fm-settings-button');
    if (lastSeparator === undefined || settingsButton === null) {
      throw new Error('Missing activity separator or Settings button');
    }
    expect(
      lastSeparator.compareDocumentPosition(settingsButton) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    root.querySelector<HTMLButtonElement>('.fm-activity-count')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-activity-popover')?.textContent).toContain('1 entry scanned'),
    );
    expect(root.querySelector('.fm-activity-count')?.getAttribute('aria-label')).toContain(
      '1 background activity',
    );
    const activity = root.querySelector<HTMLButtonElement>('.fm-activity-item');
    expect(activity?.textContent).toContain('Updating semantic index');
    expect(activity?.textContent).toContain('Open Semantic settings');
    client.emit({
      eventId: 802,
      timestamp: new Date().toISOString(),
      payload: {
        type: 'semantic.ingestionProgress',
        jobId: 'root:one',
        stage: 'embedding',
        completed: 64,
        total: 0,
        errors: 0,
      },
    });
    await vi.waitFor(() => expect(activity?.textContent).toContain('64 entries scanned'));
    expect(root.querySelector('.fm-activity-popover')?.textContent).toContain(
      'Open Semantic settings',
    );
    client.emit({
      eventId: 803,
      timestamp: new Date().toISOString(),
      payload: {
        type: 'semantic.ingestionProgress',
        jobId: 'root:one',
        stage: 'complete',
        completed: 64,
        total: 0,
        errors: 0,
      },
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-activity-count')).toBeNull());
  });

  it('reports removed items without inventing a percentage for an unknown-size deletion', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const createdAt = new Date().toISOString();
    client.emit({
      eventId: 805,
      timestamp: createdAt,
      payload: {
        type: 'operation.created',
        operation: {
          id: 'large-delete',
          kind: 'delete',
          state: 'running',
          sources: [],
          progress: { completedItems: 600, completedBytes: 0 },
          conflictPolicy: 'ask',
          createdAt,
        },
      },
    });
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-activity-count')?.textContent).toBe('1'),
    );
    expect(root.querySelector('.fm-activity-count')?.getAttribute('aria-label')).toBe(
      '1 background activity: Delete',
    );
    root.querySelector<HTMLButtonElement>('.fm-activity-count')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-activity-popover')?.textContent).toContain('600 items'),
    );
  });

  it('keeps failed indexing visible until its details are opened', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    client.emit({
      eventId: 811,
      timestamp: new Date().toISOString(),
      payload: {
        type: 'semantic.ingestionProgress',
        jobId: 'root:failed',
        stage: 'failed',
        completed: 0,
        total: 0,
        errors: 1,
      },
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-activity-failed')).not.toBeNull());
    expect(root.querySelector('.fm-activity-failed')?.classList.contains('fm-activity-busy')).toBe(
      false,
    );
    root.querySelector<HTMLButtonElement>('.fm-activity-failed')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-activity-popover')?.textContent).toContain(
        '1 source failed to index',
      ),
    );
    root.querySelector<HTMLButtonElement>('.fm-activity-item')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-activity-count')).toBeNull());
  });

  it('clears a failed indexing warning from its trash button without opening settings', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    client.emit({
      eventId: 812,
      timestamp: new Date().toISOString(),
      payload: {
        type: 'semantic.ingestionProgress',
        jobId: 'root:failed-dismiss',
        stage: 'failed',
        completed: 0,
        total: 0,
        errors: 1,
      },
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-activity-failed')).not.toBeNull());
    root.querySelector<HTMLButtonElement>('.fm-activity-failed')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-activity-dismiss')).not.toBeNull());
    root.querySelector<HTMLButtonElement>('.fm-activity-dismiss')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-activity-count')).toBeNull());
    expect(root.querySelector('.fm-activity-popover')).toBeNull();
  });

  it('previews modified function-key commands while a modifier is held', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    vi.spyOn(client, 'listActions').mockImplementation(async () => {
      const actions = await new MockFileManagerClient().listActions();
      return [
        ...actions.filter((action) => action.id !== 'core.quickLook'),
        {
          id: 'core.quickLook',
          title: 'Quick Look',
          category: 'fileOperations',
          defaultShortcuts: [{ key: 'F3', shift: true }],
          contextRequirements: { featureAvailable: true, requiresSingleSelection: true },
          source: { kind: 'core' },
        },
      ];
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F3 View'),
    );
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift', shiftKey: true }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F3 Quick Look'),
    );

    document.dispatchEvent(new KeyboardEvent('keyup', { key: 'Shift' }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F3 View'),
    );

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Alt', altKey: true }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain(
        'F3 Open Externally',
      ),
    );
    const externalOpenKey = [...root.querySelectorAll<HTMLElement>('.fm-function-key')].find(
      (span) => span.textContent?.includes('F3 Open Externally'),
    );
    externalOpenKey?.click();
    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Shift', altKey: true, shiftKey: true }),
    );
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F4 External Edit'),
    );

    window.dispatchEvent(new Event('blur'));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-function-key-bar')?.textContent).toContain('F3 View'),
    );
  });

  it('opens the command palette with Ctrl+P, supports keyboard invocation, and restores focus', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    const calculateFolderSize = vi.spyOn(client, 'calculateFolderSize');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    const trigger = root.querySelector<HTMLButtonElement>(
      '.fm-workspace-toolbar .fm-command-palette-trigger',
    );
    trigger?.focus();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    const input = root.querySelector<HTMLInputElement>('.mm-command-palette-search input');
    expect(input).not.toBeNull();
    input?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    // The materialized palette initially focuses the first available ranked command; folder size
    // runs client-side on the cursor folder instead of the (effect-less) backend invoke.
    await vi.waitFor(() => expect(calculateFolderSize).toHaveBeenCalledOnce());
    expect(invokeAction).not.toHaveBeenCalled();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    root
      .querySelector('.mm-command-palette-search input')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-command-palette')).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it('toggles the directory-tree sidebar from the command palette (task 0139)', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    const input = root.querySelector<HTMLInputElement>('.mm-command-palette-search input');
    expect(input).not.toBeNull();
    if (input !== null) {
      input.value = 'directory tree';
      input.dispatchEvent(new Event('input'));
    }
    m.redraw.sync();
    input?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    input?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    // A purely frontend UI toggle - never reaches the backend action-invoke endpoint.
    expect(invokeAction).not.toHaveBeenCalled();
    await vi.waitFor(() => expect(root.querySelector('.fm-directory-tree')).not.toBeNull());
    expect(root.querySelector('.fm-command-palette')).toBeNull();
  });

  it('shows and hides the Operations Centre from the command palette', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    const invokeOperationCentreToggle = async (expectedTitle: string) => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, bubbles: true }),
      );
      m.redraw.sync();
      const input = root.querySelector<HTMLInputElement>('.mm-command-palette-search input');
      if (input === null) throw new Error('command palette did not open');
      input.value = 'operations centre';
      input.dispatchEvent(new Event('input'));
      m.redraw.sync();
      expect(root.querySelector('.fm-command-palette')?.textContent).toContain(expectedTitle);
      input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    };

    await invokeOperationCentreToggle('Show Operations Centre');
    await vi.waitFor(() => expect(root.querySelector('.fm-operation-centre')).not.toBeNull());
    await invokeOperationCentreToggle('Hide Operations Centre');
    await vi.waitFor(() => expect(root.querySelector('.fm-operation-centre')).toBeNull());
    expect(invokeAction).not.toHaveBeenCalled();
  });

  it('opens the created template file (not its parent directory) in the editor', async () => {
    const client = new MockFileManagerClient();
    // The editor loads entry.location; the created file must be addressed by its own location,
    // otherwise the load inspects the parent directory and fails with "Unable to load file".
    const startOperation = vi.spyOn(client, 'startOperation');
    const loadEditableFile = vi.spyOn(client, 'loadEditableFile').mockResolvedValue({
      content: '',
      revision: 'created-revision',
      size: 0,
    } as EditableFile);
    // The mock registry has no template action; add the real one so the palette can open the picker.
    const registered = await client.listActions();
    const folderAction = registered.find((action) => action.id === 'core.createDirectory');
    if (folderAction === undefined) throw new Error('core.createDirectory missing');
    vi.spyOn(client, 'listActions').mockResolvedValue([
      ...registered,
      { ...folderAction, id: 'core.newFromTemplate', title: 'New File from Template' },
    ]);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('.mm-command-palette-search input');
    if (input === null) throw new Error('command palette did not open');
    input.value = 'template';
    input.dispatchEvent(new Event('input'));
    m.redraw.sync();
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelector('.fm-command-palette')?.textContent).toContain('Template');
    });
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    // The picker dialog opens with the first built-in template (Text file → "new_file.txt").
    await vi.waitFor(() => expect(root.querySelector('.fm-new-from-template')).not.toBeNull());
    // Selecting a template names the file (mirrors the user picking/confirming a template).
    root.querySelector<HTMLButtonElement>('.fm-terminal-picker__item')?.click();
    m.redraw.sync();
    [...root.querySelectorAll<HTMLButtonElement>('.fm-dense-modal button')]
      .find((button) => button.textContent?.trim() === 'Create' && !button.disabled)
      ?.click();
    m.redraw.sync();

    await vi.waitFor(() => expect(loadEditableFile).toHaveBeenCalledOnce(), { timeout: 5000 });
    expect(startOperation).toHaveBeenCalledOnce();
    const request = loadEditableFile.mock.calls[0]?.[0];
    expect(request?.location.uri).toContain('new_file.txt');
    expect(request?.location.uri).not.toBe('mock:///');
  });

  it('opens F7 validation and selects the directory after a reset refresh', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F7', bubbles: true }));
    m.redraw.sync();
    const input = document.querySelector<HTMLInputElement>('#create-directory-name');
    expect(document.activeElement).toBe(input);
    if (!input) throw new Error('create-directory input missing');
    // The cursor entry's name is pre-filled and selected, so typing replaces it.
    expect(input.value).toBe('Applications');
    expect(input.selectionStart).toBe(0);
    expect(input.selectionEnd).toBe('Applications'.length);
    input.value = '';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(startOperation).not.toHaveBeenCalled();
    input.value = 'New folder';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    const create = (): HTMLButtonElement | undefined =>
      [...root.querySelectorAll<HTMLButtonElement>('button')].find(
        (button) => button.textContent?.trim() === 'Create',
      );
    await vi.waitFor(() => expect(create()).toBeDefined());
    create()?.click();
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    const request = startOperation.mock.calls[0]?.[0];
    expect(request).toMatchObject({
      type: 'createDirectory',
      name: 'New folder',
      createIntermediateDirectories: false,
    });
    const workspace = await client.getWorkspace((await client.listWorkspaces())[0]?.id ?? '');
    const paneId = workspace.activePaneId;
    const snapshot = await client.listDirectory({
      workspaceId: workspace.id,
      paneId,
      requestId: 'selection-test',
      location: request?.destination ?? { providerId: 'file', uri: 'mock:///' },
    });
    client.emit({
      eventId: 99,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            revision: snapshot.revision + 1,
            entries: [
              ...snapshot.entries,
              {
                id: 'created-folder',
                name: 'New folder',
                kind: 'directory',
                location: {
                  providerId: request?.destination?.providerId ?? 'file',
                  uri: `${request?.destination?.uri ?? 'mock://'}New%20folder`,
                },
                hidden: false,
                readOnly: false,
                metadataRevision: 0,
              },
            ],
          },
        },
      },
    });

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-selected-row')?.textContent).toContain('New folder'),
    );
  });

  it('moves the cursor to the preceding file after F6 removes its entry', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const rows = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])];
    const target = rows[2];
    const precedingName = rows[1]?.querySelector('[role="gridcell"]')?.textContent?.trim();
    const targetName = target?.querySelector('[role="gridcell"]')?.textContent?.trim();
    expect(precedingName).toBeTruthy();
    expect(targetName).toBeTruthy();
    target?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F6', bubbles: true }));

    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    const request = startOperation.mock.calls[0]?.[0];
    if (request === undefined) throw new Error('move request missing');
    expect(request).toMatchObject({ type: 'move' });
    const movedUri = request?.type === 'move' ? request.sources[0]?.uri : undefined;
    const workspace = await client.getWorkspace((await client.listWorkspaces())[0]?.id ?? '');
    const paneId = workspace.activePaneId;
    const snapshot = await client.listDirectory({
      workspaceId: workspace.id,
      paneId,
      requestId: 'move-cursor-test',
      location: snapshotLocation(request),
    });
    client.emit({
      eventId: 100,
      timestamp: '2026-07-31T12:00:01Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'reset',
          snapshot: {
            ...snapshot,
            revision: snapshot.revision + 1,
            entries: snapshot.entries.filter((entry) => entry.location.uri !== movedUri),
          },
        },
      },
    });

    await vi.waitFor(() =>
      expect(
        activePane?.querySelector('.fm-cursor-row [role="gridcell"]')?.textContent?.trim(),
      ).toBe(precedingName),
    );
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    await vi.waitFor(() =>
      expect(
        activePane?.querySelector('.fm-cursor-row [role="gridcell"]')?.textContent?.trim(),
      ).toBe(precedingName),
    );
  });

  function snapshotLocation(request: Parameters<MockFileManagerClient['startOperation']>[0]) {
    if (request.type !== 'move') return { providerId: 'file', uri: 'mock:///' };
    const source = request.sources[0];
    if (source === undefined) return { providerId: 'file', uri: 'mock:///' };
    return {
      providerId: source.providerId,
      uri: source.uri.slice(0, Math.max(0, source.uri.lastIndexOf('/')) + 1),
    };
  }

  async function confirmRoutineOperation(label: string): Promise<void> {
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation-confirmation-modal.active')).not.toBeNull(),
    );
    const modal = root.querySelector('.fm-operation-confirmation-modal.active');
    const button = [...(modal?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find(
      (candidate) => candidate.textContent?.trim() === label,
    );
    if (!button) {
      throw new Error(`confirmation button ${label} missing in: ${modal?.textContent ?? ''}`);
    }
    button.click();
  }

  it('copies one selected file to the other pane with F5', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true }));

    expect(startOperation).not.toHaveBeenCalled();
    await vi.waitFor(() => expect(document.activeElement?.textContent?.trim()).toBe('Copy'));
    window.dispatchEvent(new Event('focus'));
    expect(document.activeElement?.textContent?.trim()).toBe('Copy');
    const tab = (): void => {
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }),
      );
    };
    // The "verify copied files" checkbox (task 0302) sits between the two buttons.
    tab();
    expect(
      document.activeElement?.matches('.fm-operation-confirmation-verify [role="checkbox"]'),
    ).toBe(true);
    // ...then "keep modification times" (task 0494).
    tab();
    expect(
      document.activeElement?.matches('.fm-operation-confirmation-verify [role="checkbox"]'),
    ).toBe(true);
    tab();
    expect(document.activeElement?.textContent?.trim()).toBe('Cancel');
    await confirmRoutineOperation('Copy');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'copy',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
    await vi.waitFor(() => expect(activePane?.querySelector('.fm-selected-row')).toBeNull());
  });

  it('packages the selected entries into a ZIP with Alt+F5', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F5', altKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(root.textContent).toContain('Create archive'));
    // Named after the packed item, and selected so typing replaces it.
    await vi.waitFor(() =>
      expect(document.querySelector<HTMLInputElement>('#archive-create-name')?.value).toBe('.env'),
    );
    document
      .querySelector<HTMLInputElement>('#archive-create-name')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'createArchive',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///.env.zip' },
    });
  });

  it('moves the selected entries into a ZIP with Alt+Shift+F5', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F5', altKey: true, shiftKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(root.textContent).toContain('Move to archive'));
    // Named after the packed item, and selected so typing replaces it.
    await vi.waitFor(() =>
      expect(document.querySelector<HTMLInputElement>('#archive-create-name')?.value).toBe('.env'),
    );
    document
      .querySelector<HTMLInputElement>('#archive-create-name')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'moveToArchive',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///.env.zip' },
    });
  });

  it('copies one selected file to the other pane by clicking the F5 footer hint (Tauri parity fix)', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    m.redraw.sync();
    const footerKey = [...root.querySelectorAll<HTMLElement>('.fm-function-key')].find((span) =>
      span.textContent?.includes('F5 Copy'),
    );
    expect(footerKey).not.toBeUndefined();
    footerKey?.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: 1 }));

    expect(startOperation).not.toHaveBeenCalled();
    await confirmRoutineOperation('Copy');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'copy',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
  });

  it('routes a click in the neighboring F6 button cell to Move, not Copy', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])]
      .find((row) => row.textContent?.includes('.env'))
      ?.click();
    m.redraw.sync();
    const keys = [...root.querySelectorAll<HTMLButtonElement>('.fm-function-key')];
    const move = keys.find((key) => key.textContent?.includes('F6 Move'));
    expect(move?.previousElementSibling?.textContent).toContain('F5 Copy');
    move?.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: 9999 }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation-confirmation-modal.active')).not.toBeNull(),
    );
    const modal = root.querySelector('.fm-operation-confirmation-modal.active');
    expect(
      [...(modal?.querySelectorAll<HTMLButtonElement>('button') ?? [])].some(
        (button) => button.textContent?.trim() === 'Move',
      ),
    ).toBe(true);
    expect(
      [...(modal?.querySelectorAll<HTMLButtonElement>('button') ?? [])].some(
        (button) => button.textContent?.trim() === 'Copy',
      ),
    ).toBe(false);
  });

  it('trashes the selected file with F8 when core.trash owns the shortcut (task 0043)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.trash',
        title: 'Trash',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'F8' }, { key: 'Delete' }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'core.delete',
        title: 'Delete',
        category: 'fileOperations',
        defaultShortcuts: [
          { key: 'F8', shift: true },
          { key: 'Delete', shift: true },
        ],
        contextRequirements: {},
        source: { kind: 'core' },
      },
    ]);
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F8', bubbles: true }));

    expect(startOperation).not.toHaveBeenCalled();
    await confirmRoutineOperation('Move to Trash');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'trash',
      sources: [{ uri: 'mock:///.env' }],
      conflictPolicy: 'ask',
    });
  });

  it('scans a .app cursor entry and opens the uninstall review checklist (task 0148)', async () => {
    const client = new MockFileManagerClient();
    const originalListActions = client.listActions.bind(client);
    vi.spyOn(client, 'listActions').mockImplementation(async (...args) => {
      const actions = await originalListActions(...args);
      // Only override this one action's shortcut/availability - replacing the whole list would
      // also drop `core.open`'s Enter shortcut, breaking this test's own directory navigation.
      return actions.map((action) =>
        action.id === 'core.uninstallApplication'
          ? {
              ...action,
              defaultShortcuts: [{ key: 'u', ctrl: true, alt: true }],
              contextRequirements: { requiresSingleSelection: true },
            }
          : action,
      );
    });
    const discover = vi.spyOn(client, 'discoverApplicationUninstallCandidates').mockResolvedValue({
      bundleIdentifier: 'com.example.Widget',
      productName: 'Widget',
      relatedFiles: [
        {
          location: { providerId: 'file', uri: 'mock:///Applications/Widget-support' },
          sizeBytes: 4096,
          removable: true,
        },
      ],
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    const applications = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((row) =>
      row.textContent?.includes('Applications'),
    );
    applications?.click();
    m.redraw.sync();
    const activePane = applications?.closest<HTMLElement>('.fm-pane');
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane?.textContent).toContain('Widget.app'));

    const widget = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('Widget.app'),
    );
    widget?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'u', ctrlKey: true, altKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(discover).toHaveBeenCalledOnce());
    expect(discover.mock.calls[0]?.[0]).toMatchObject({
      location: { uri: 'mock:///Applications/Widget.app' },
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Uninstall Widget'));
    expect(root.textContent).toContain('/Applications/Widget-support');

    // Confirm-then-trash flow (task 0148): confirming the checklist must delete nothing itself -
    // it reuses the exact same Trash-first `startOperation` path as `core.trash`, targeting the
    // bundle plus whatever related file the user left checked.
    const startOperation = vi.spyOn(client, 'startOperation');
    const removeDockIcon = vi.spyOn(client, 'removeApplicationDockIcon');
    const confirmButton = [...root.querySelectorAll<HTMLButtonElement>('button')].find(
      (button) => button.textContent === 'Move to Trash',
    );
    confirmButton?.click();

    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'trash',
      sources: [
        { uri: 'mock:///Applications/Widget.app' },
        { uri: 'mock:///Applications/Widget-support' },
      ],
    });

    // Best-effort Dock cleanup (task 0148 follow-up): fired alongside the Trash operation, not
    // gating it.
    await vi.waitFor(() => expect(removeDockIcon).toHaveBeenCalledOnce());
    expect(removeDockIcon.mock.calls[0]?.[0]).toMatchObject({
      location: { uri: 'mock:///Applications/Widget.app' },
    });
  });

  it('does nothing for the uninstall shortcut when the cursor entry is not a .app bundle', async () => {
    const client = new MockFileManagerClient();
    const originalListActions = client.listActions.bind(client);
    vi.spyOn(client, 'listActions').mockImplementation(async (...args) => {
      const actions = await originalListActions(...args);
      return actions.map((action) =>
        action.id === 'core.uninstallApplication'
          ? {
              ...action,
              defaultShortcuts: [{ key: 'u', ctrl: true, alt: true }],
              contextRequirements: { requiresSingleSelection: true },
            }
          : action,
      );
    });
    const discover = vi.spyOn(client, 'discoverApplicationUninstallCandidates');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'u', ctrlKey: true, altKey: true, bubbles: true }),
    );

    expect(discover).not.toHaveBeenCalled();
  });

  it('deletes the cursor entry with Shift+F8 even when no explicit selection remains', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.trash',
        title: 'Trash',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'F8' }, { key: 'Delete' }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'core.delete',
        title: 'Delete',
        category: 'fileOperations',
        defaultShortcuts: [
          { key: 'F8', shift: true },
          { key: 'Delete', shift: true },
        ],
        contextRequirements: {},
        source: { kind: 'core' },
      },
    ]);
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    if (file === undefined) throw new Error('fixture file row missing');
    file.click();
    activePane?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    m.redraw.sync();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F8', shiftKey: true, bubbles: true }),
    );

    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-permanent-delete-modal')
          ?.closest('[role="dialog"]')
          ?.getAttribute('aria-hidden'),
      ).toBe('false'),
    );
    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'delete',
      sources: [{ uri: 'mock:///.env' }],
      conflictPolicy: 'ask',
    });
  });

  it('confirms permanent deletion before starting a large directory plan', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const folder = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('Documents'),
    );
    if (folder === undefined) throw new Error('fixture directory row missing');
    folder.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F8', shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-permanent-delete-modal')
          ?.closest('[role="dialog"]')
          ?.getAttribute('aria-hidden'),
      ).toBe('false'),
    );
    expect(startOperation).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-permanent-delete-modal')?.textContent).not.toContain('0 items');

    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-cancel')?.click();
    expect(startOperation).not.toHaveBeenCalled();
    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-permanent-delete-modal')
          ?.closest('[role="dialog"]')
          ?.getAttribute('aria-hidden') ?? 'true',
      ).toBe('true'),
    );
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F8', shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-permanent-delete-modal')
          ?.closest('[role="dialog"]')
          ?.getAttribute('aria-hidden'),
      ).toBe('false'),
    );
    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(
      root
        .querySelector('.fm-permanent-delete-modal')
        ?.closest('[role="dialog"]')
        ?.getAttribute('aria-hidden') ?? 'true',
    ).toBe('true');
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'delete',
      permanentDeleteConfirmed: true,
    });
  });

  it('invokes core.openWith on the selected file with Ctrl+Enter (Marta shortcut, task 0086/0087)', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction.mock.calls[0]?.[0]).toMatchObject({
      actionId: 'core.openWith',
      parameters: { uri: 'mock:///.env' },
    });
  });

  it('invokes the external core.edit action on the selected file with Shift+Alt+F4', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F4', shiftKey: true, altKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction.mock.calls[0]?.[0]).toMatchObject({
      actionId: 'core.edit',
      parameters: { uri: 'mock:///.env' },
    });
  });

  it('does not repurpose Ctrl+F4 as external edit', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F4', ctrlKey: true, bubbles: true }),
    );

    await Promise.resolve();
    expect(invokeAction).not.toHaveBeenCalled();
  });

  it('opens extensionless text files in the opposite pane with F4', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F4', bubbles: true }));
    await vi.waitFor(() => expect(root.querySelector('.fm-file-editor')).not.toBeNull());
    expect(invokeAction).not.toHaveBeenCalled();
  });

  it('shows a toast without leaving an editor pane when F4 targets a binary file', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'loadEditableFile').mockRejectedValue(
      new ApiError(400, {
        code: 'invalidRequest',
        message: 'binary files cannot be edited in-app; use the external editor',
        details: { reason: 'editorBinaryFile' },
      }),
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F4', bubbles: true }));

    await vi.waitFor(() =>
      expect(document.querySelector('.toast')?.textContent).toContain(
        'Binary files cannot be edited in Procyon.',
      ),
    );
    expect(root.querySelector('.fm-file-editor')).toBeNull();
    Toast.dismissAll();
    await vi.waitFor(() => expect(document.getElementById('toast-container')).toBeNull());
  });

  it('opens the Lister viewer in the opposite pane with F3 (task 0088)', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));

    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());
    // The viewer occupies a tab in the OPPOSITE pane, leaving the active pane's directory
    // listing (and its selection) untouched, and never falling back to the OS-open action.
    expect(root.querySelector('[data-active="true"] > .fm-pane .fm-file-viewer')).toBeNull();
    const inactivePane = root.querySelector('[data-active="false"] > .fm-pane');
    expect(inactivePane?.classList.contains('fm-pane-viewer')).toBe(true);
    expect(inactivePane?.querySelectorAll('.fm-pane-tab')).toHaveLength(2);
    expect(inactivePane?.querySelector('.fm-file-viewer')?.textContent).toContain('.env');
    expect(inactivePane?.querySelector('.fm-file-viewer-summary')).toBeNull();
    expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'addTransientTab', paneId: 'right' }),
      undefined,
    );
    expect(invokeAction).not.toHaveBeenCalled();
  });

  describe('viewer in a separate window setting', () => {
    async function openWithF3(client: MockFileManagerClient): Promise<void> {
      m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
      await vi.waitFor(() => expect(root.textContent).toContain('.env'));
      const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
      const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
        (row) => row.textContent?.includes('.env'),
      );
      file?.click();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    }

    it('opens F3 in its own window instead of a pane tab when enabled', async () => {
      const client = new MockFileManagerClient();
      const openViewerWindow = vi.fn().mockResolvedValue(undefined);
      Object.assign(client, { openViewerWindow });
      vi.spyOn(client, 'getSettings').mockResolvedValue({
        ...(await client.getSettings()),
        viewerInSeparateWindow: true,
      });
      const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
      await openWithF3(client);

      await vi.waitFor(() => expect(openViewerWindow).toHaveBeenCalledTimes(1));
      const [token, title] = openViewerWindow.mock.calls[0] ?? [];
      expect(title).toBe('.env');
      expect(decodeViewerRequest(`?viewer=${token}`)?.entry.name).toBe('.env');
      expect(root.querySelector('.fm-file-viewer')).toBeNull();
      expect(dispatchWorkspaceCommand).not.toHaveBeenCalledWith(
        expect.objectContaining({ type: 'addTransientTab' }),
        undefined,
      );
    });

    it('falls back to the in-pane viewer when the window cannot be opened', async () => {
      const client = new MockFileManagerClient();
      Object.assign(client, { openViewerWindow: vi.fn().mockRejectedValue(new Error('blocked')) });
      vi.spyOn(client, 'getSettings').mockResolvedValue({
        ...(await client.getSettings()),
        viewerInSeparateWindow: true,
      });
      await openWithF3(client);
      await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());
    });
  });

  it('offers F3 summaries only when semantic components and a generation profile are ready', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'qwen3:8b',
      credential: null,
      advanced: {
        contextWindow: 8192,
        maximumAnswerTokens: 1024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    const originalListDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      const snapshot = await originalListDirectory(request, signal);
      return {
        ...snapshot,
        entries: snapshot.entries.map((entry) =>
          entry.name === '.env'
            ? {
                ...entry,
                id: 'entry-notes',
                name: 'notes.md',
                extension: 'md',
                location: { ...entry.location, uri: 'mock:///notes.md' },
              }
            : entry,
        ),
      };
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(directoryRowNamed(root, 'notes.md')).not.toBeUndefined());
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    directoryRowNamed(activePane, 'notes.md')?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));

    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer-summary')).not.toBeNull());
  });

  it('offers no summary for data files such as JSON', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'qwen3:8b',
      credential: null,
      advanced: {
        contextWindow: 8192,
        maximumAnswerTokens: 1024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    directoryRowNamed(activePane, '.env')?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));

    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());
    expect(root.querySelector('.fm-file-viewer-summary')).toBeNull();
  });

  it('opens an external-only F3 video in the OS default player', async () => {
    const client = new MockFileManagerClient();
    const originalListDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      const snapshot = await originalListDirectory(request, signal);
      return {
        ...snapshot,
        entries: snapshot.entries.map((entry) =>
          entry.name === '.env'
            ? {
                ...entry,
                id: 'entry-movie',
                name: 'movie.mkv',
                extension: 'mkv',
                size: 3,
                location: { ...entry.location, uri: 'mock:///movie.mkv' },
              }
            : entry,
        ),
      };
    });
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'movie.mkv')).not.toBeUndefined());
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = directoryRowNamed(activePane, 'movie.mkv');
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-file-viewer-open-externally')).not.toBeNull(),
    );

    root.querySelector<HTMLButtonElement>('.fm-file-viewer-open-externally')?.click();

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction.mock.calls[0]?.[0]).toMatchObject({
      actionId: 'core.open',
      parameters: { uri: 'mock:///movie.mkv' },
    });
  });

  it('toggles an existing Lister tab for the cursor file and ignores other selected files', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const rows = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])];
    const first = rows.find((row) => row.textContent?.includes('.env'));
    const second = directoryRowNamed(activePane, '日本語.txt');
    first?.click();
    second?.dispatchEvent(new MouseEvent('click', { ctrlKey: true, bubbles: true }));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());
    expect(root.querySelector('.fm-file-viewer-title')?.textContent).toContain('日本語.txt');

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).toBeNull());
  });

  it('reuses the Lister tab for a different cursor file and toggles the new file closed', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const sourcePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const rows = [...(sourcePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])];
    const first = rows.find((row) => row.textContent?.includes('.env'));
    const second = directoryRowNamed(sourcePane, '日本語.txt');

    first?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-file-viewer-title')?.textContent).toContain('.env'),
    );

    second?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-file-viewer-title')?.textContent).toContain('日本語.txt'),
    );
    const viewerPane = root.querySelector<HTMLElement>('.fm-pane-viewer');
    expect(viewerPane?.querySelectorAll('.fm-pane-tab')).toHaveLength(2);

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).toBeNull());
  });

  it('pre-populates and highlights the content-search term in the viewer when F3-ing a content-search result (task 0089 follow-up)', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const contentInput = root.querySelector<HTMLInputElement>('#find-files-content-query');
    if (contentInput === null) throw new Error('find files input missing');
    contentInput.value = 'ERROR';
    contentInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    contentInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    // Wait for the search results tab (marked with the search icon, task 0089 follow-up) to
    // replace the dialog, confirming the async startSearch()/navigate() completed.
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-pane-tab-title')?.textContent).toBe('ERROR'),
    );
    expect(root.querySelector('.fm-pane-tab-content-search-icon')).not.toBeNull();
    const activePane = () => root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    expect(
      [...(activePane()?.querySelectorAll('.fm-breadcrumb-segment') ?? [])].map(
        (segment) => segment.textContent,
      ),
    ).toEqual(['Search results · ERROR']);
    const resultRow = () => activePane()?.querySelector<HTMLElement>('.fm-grouped-entry');
    await vi.waitFor(() => expect(resultRow()).not.toBeUndefined());
    resultRow()?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));

    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());
    // Assert the search bar is pre-populated with the content-search query
    const searchInput = root.querySelector<HTMLInputElement>('.fm-file-viewer input[type="text"]');
    expect(searchInput).not.toBeNull();
    expect(searchInput?.value).toBe('ERROR');
  });

  it('handles failed, empty, and matched searches from a selected bundled concept', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const workspace = await client.startWorkspace();
    const status = await client.getSemanticLibraryStatus();
    const [indexed] = await client.listKnowledgeRoots({ workspaceId: workspace.id });
    if (!indexed) throw new Error('Missing indexed mock root');
    vi.spyOn(client, 'getSemanticLibraryStatus').mockResolvedValue({
      ...status,
      roots: [
        {
          id: indexed.rootId,
          location: indexed.location,
          recursive: true,
          stableIdentityVerified: true,
          workspaceReferences: [workspace.id],
          eligibilityOverrides: [],
          eligibilityReasonCounts: [],
          ocrRequiredFiles: [],
          availability: { state: 'available' },
          reconciliationGeneration: 4,
          indexedGeneration: 4,
          exclusions: [],
          attachedVocabularyIds: [],
        },
      ],
    });
    vi.spyOn(client, 'listKnowledgeRoots').mockResolvedValue([{ ...indexed, indexedSources: 3 }]);
    let rejectStart: ((error: Error) => void) | undefined;
    const startSearch = vi.spyOn(client, 'startSearch').mockImplementation(
      () =>
        new Promise<never>((_resolve, reject) => {
          rejectStart = reject;
        }),
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-find-files-modal.active')).not.toBeNull(),
    );
    await clickFindByConcept();
    await vi.waitFor(() => expect(root.querySelector('#find-files-concept')).not.toBeNull());
    const filter = root.querySelector<HTMLInputElement>('#find-files-concept');
    if (!filter) throw new Error('Concept filter missing');
    filter.value = 'Mental stress';
    filter.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-find-concept-choice')?.textContent).toContain('Mental stress'),
    );
    root.querySelector<HTMLButtonElement>('.fm-find-concept-choice')?.click();
    m.redraw.sync();
    const submit = [
      ...root.querySelectorAll<HTMLButtonElement>(
        '.fm-find-files-modal.active .modal-footer button',
      ),
    ].find((button) => button.textContent?.trim() === 'Search');
    expect(submit?.disabled).toBe(false);
    submit?.click();
    await vi.waitFor(() => expect(startSearch).toHaveBeenCalledOnce());
    expect(startSearch.mock.calls[0]?.[0].structuredQuery?.semantic?.query).toContain(
      'Mental stress',
    );
    expect(startSearch.mock.calls[0]?.[0].structuredQuery?.semantic?.selectedConcept).toEqual({
      vocabularyId: 'unesco-psychology',
      conceptUri: 'http://vocabularies.unesco.org/thesaurus/concept13013',
    });
    const syntheticQuery = startSearch.mock.calls[0]?.[0].structuredQuery?.semantic?.query;
    if (!syntheticQuery) throw new Error('Missing synthetic concept query');
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-find-files-body [role="status"]')?.textContent).toContain(
        'Starting search',
      ),
    );
    rejectStart?.(new Error('Synthetic worker unavailable'));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-find-files-body [role="alert"]')?.textContent).toContain(
        'Synthetic worker unavailable',
      ),
    );
    startSearch.mockRestore();
    const retry = vi.spyOn(client, 'startSearch');
    const syntheticPngSnapshot = (snapshot: Awaited<ReturnType<typeof client.navigatePane>>) =>
      !snapshot.location.uri.startsWith('search://')
        ? snapshot
        : {
            ...snapshot,
            entries: snapshot.entries.map((hit) => {
              const { extension: _extension, ...withoutExtension } = hit;
              return {
                ...withoutExtension,
                id: 'synthetic-page-000',
                location: { providerId: 'mock', uri: 'mock:///Documents/page_000.png' },
                name: 'page_000.png',
                mimeType: 'image/png',
              };
            }),
          };
    const navigatePane = client.navigatePane.bind(client);
    vi.spyOn(client, 'navigatePane').mockImplementation(async (request, signal) => {
      return syntheticPngSnapshot(await navigatePane(request, signal));
    });
    const listDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      return syntheticPngSnapshot(await listDirectory(request, signal));
    });
    const readFileRange = vi.spyOn(client, 'readFileRange').mockResolvedValue({
      data: [137, 80, 78, 71, 13, 10, 26, 10],
      offset: 0,
      length: 8,
      eof: true,
      probablyBinary: true,
    });
    [...root.querySelectorAll<HTMLButtonElement>('.modal-footer button')]
      .find((button) => button.textContent?.trim() === 'Search')
      ?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-find-files-modal.active')).toBeNull());
    await vi.waitFor(() =>
      expect(
        [...root.querySelectorAll('.fm-semantic-evidence[role="status"]')].some((element) =>
          element.textContent?.includes('No matches'),
        ),
      ).toBe(true),
    );
    expect(retry).toHaveBeenCalledOnce();
    expect((await retry.mock.results[0]?.value)?.executionMode).toBe('semantic');
    expect(root.querySelector('.fm-find-files-modal.active')).toBeNull();
    expect(
      [...root.querySelectorAll('.fm-breadcrumb')].some((breadcrumb) =>
        breadcrumb.textContent?.includes('Mental stress (UNESCO)'),
      ),
    ).toBe(true);

    const location = { providerId: 'mock', uri: 'mock:///Documents/report.pdf' };
    const file = await client.loadEditableFile({ location });
    await client.saveEditableFile({
      location,
      content: syntheticQuery,
      expectedRevision: file.revision,
      overwriteConflict: false,
    });
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-find-files-modal.active')).not.toBeNull(),
    );
    await clickFindByConcept();
    await vi.waitFor(() => expect(root.querySelector('#find-files-concept')).not.toBeNull());
    const nextFilter = root.querySelector<HTMLInputElement>('#find-files-concept');
    if (!nextFilter) throw new Error('Concept filter missing on retry');
    nextFilter.value = 'Mental stress';
    nextFilter.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();
    await vi.waitFor(() => expect(root.querySelector('.fm-find-concept-choice')).not.toBeNull());
    root.querySelector<HTMLButtonElement>('.fm-find-concept-choice')?.click();
    m.redraw.sync();
    const retrySubmit = [
      ...root.querySelectorAll<HTMLButtonElement>(
        '.fm-find-files-modal.active .modal-footer button',
      ),
    ].find((button) => button.textContent?.trim() === 'Search');
    expect(retrySubmit?.disabled).toBe(false);
    retrySubmit?.click();
    await vi.waitFor(() => expect(retry).toHaveBeenCalledTimes(2));
    const matchResponse = await retry.mock.results[1]?.value;
    expect(matchResponse?.semanticResults).toHaveLength(1);
    await vi.waitFor(() =>
      expect(
        [...root.querySelectorAll('.fm-pane-tab')].filter((tab) =>
          tab.textContent?.includes('Related to Mental stress (UNESCO)'),
        ),
      ).toHaveLength(2),
    );
    const latestTab = [...root.querySelectorAll('.fm-pane-tab')]
      .filter((tab) => tab.textContent?.includes('Related to Mental stress (UNESCO)'))
      .at(-1);
    const resultsPane = latestTab?.closest('.fm-pane');
    await vi.waitFor(() => {
      expect(
        [...(resultsPane?.querySelectorAll('.fm-directory-row') ?? [])].some((row) =>
          row.textContent?.includes('page_000'),
        ),
      ).toBe(true);
      expect(resultsPane?.querySelector('.fm-semantic-evidence')).toBeNull();
    });
    expect(retry).toHaveBeenCalledTimes(2);
    expect(resultsPane?.querySelector('.fm-search-results-title')?.textContent).toBe(
      'Search results · Mental stress (UNESCO)',
    );
    expect(resultsPane?.querySelector('.fm-search-result-scope')?.textContent).toBe(
      'All enrolled folders',
    );
    const pngRow = [
      ...(resultsPane?.querySelectorAll<HTMLElement>('.fm-grouped-entry') ?? []),
    ].find((row) => row.textContent?.includes('page_000'));
    pngRow?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() =>
      expect(
        root.querySelector('.fm-file-viewer img[src^="data:image/png;base64,"]'),
      ).not.toBeNull(),
    );
    expect(readFileRange).toHaveBeenCalledWith(
      {
        location: { providerId: 'mock', uri: 'mock:///Documents/page_000.png' },
        offset: 0,
        length: expect.any(Number),
      },
      expect.any(AbortSignal),
    );
  });

  it('closes the Lister viewer via its tab close button', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));
    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());

    const viewerPane = root.querySelector<HTMLElement>('[data-active="false"] > .fm-pane');
    const tabs = viewerPane?.querySelectorAll<HTMLButtonElement>('.fm-pane-tab');
    expect(tabs).toHaveLength(2);
    expect(tabs?.[1]?.textContent).toContain('.env');

    tabs?.[0]?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).toBeNull());
    expect(viewerPane?.querySelector('.fm-directory-table')).not.toBeNull();
    viewerPane?.querySelectorAll<HTMLButtonElement>('.fm-pane-tab')[1]?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());

    viewerPane?.querySelectorAll<HTMLButtonElement>('.fm-pane-tab-close')[1]?.click();

    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).toBeNull());
    expect(viewerPane?.classList.contains('fm-pane-viewer')).toBe(false);
    expect(viewerPane?.querySelectorAll('.fm-pane-tab')).toHaveLength(1);
  });

  it('re-fetches the listing when clicking a tab that is already active', async () => {
    // Regression test: clicking a tab that's already the active one used to be a pure no-op, so
    // an external filesystem change (e.g. a browser download landing in a folder the user is
    // already looking at) never showed up without a manual hard reload.
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const activeTab = activePane?.querySelector<HTMLButtonElement>(
      '.fm-pane-tab[aria-selected="true"]',
    );
    expect(activeTab).not.toBeUndefined();
    const callsBefore = listDirectory.mock.calls.length;

    activeTab?.click();

    await vi.waitFor(() => expect(listDirectory.mock.calls.length).toBeGreaterThan(callsBefore));
  });

  it('shows a hex dump in the Lister viewer when the content is binary', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'readFileRange').mockResolvedValue({
      data: [0, 1, 2],
      offset: 0,
      length: 3,
      eof: true,
      probablyBinary: true,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F3', bubbles: true }));

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-file-viewer-hex')?.textContent).toContain('00 01 02'),
    );
  });

  it('opens the OS default application instead of the Lister viewer with Alt+F3', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F3', altKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction.mock.calls[0]?.[0]).toMatchObject({
      actionId: 'core.view',
      parameters: { uri: 'mock:///.env' },
    });
    expect(root.querySelector('.fm-file-viewer')).toBeNull();
  });

  it('shows a brief toast instead of invoking a permanently browser-unavailable action from its shortcut', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.openWith',
        title: 'Open With…',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'Enter', ctrl: true }],
        contextRequirements: { featureAvailable: false },
        source: { kind: 'core' },
      },
    ]);
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true }),
    );

    try {
      await vi.waitFor(() => expect(document.querySelector('.toast')).not.toBeNull());
      expect(document.querySelector('.toast')?.textContent).toContain('Open With…');
      expect(invokeAction).not.toHaveBeenCalled();
    } finally {
      Toast.dismissAll();
      await vi.waitFor(() => expect(document.getElementById('toast-container')).toBeNull());
    }
  });

  it('keeps F3 View in the footer even when the OS-open fallback is unavailable in the browser (task 0088)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.view',
        title: 'View',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'F3' }],
        contextRequirements: { requiresSelection: true, requiresSingleSelection: true },
        source: { kind: 'core' },
      },
      {
        id: 'core.open',
        title: 'Open',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'Enter' }],
        contextRequirements: { featureAvailable: false },
        source: { kind: 'core' },
      },
    ]);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const footerKey = [...root.querySelectorAll<HTMLElement>('.fm-function-key')].find((span) =>
      span.textContent?.includes('F3 View'),
    );
    expect(footerKey).not.toBeUndefined();
  });

  it('keeps F4 Edit in the footer when only the OS-edit fallback is unavailable in the browser', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.edit',
        title: 'Edit',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'F4' }],
        contextRequirements: {
          requiresSelection: true,
          requiresSingleSelection: true,
          featureAvailable: false,
        },
        source: { kind: 'core' },
      },
    ]);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const footerKey = [...root.querySelectorAll<HTMLElement>('.fm-function-key')].find((span) =>
      span.textContent?.includes('F4 Edit'),
    );
    expect(footerKey).not.toBeUndefined();
  });

  it('shows a friendly toast instead of an error for the Alt+F3 OS-open fallback when it is unavailable in the browser', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.view',
        title: 'View',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'F3' }],
        contextRequirements: { requiresSelection: true, requiresSingleSelection: true },
        source: { kind: 'core' },
      },
      {
        id: 'core.open',
        title: 'Open',
        category: 'fileOperations',
        defaultShortcuts: [{ key: 'Enter' }],
        contextRequirements: { featureAvailable: false },
        source: { kind: 'core' },
      },
    ]);
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(activePane?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (row) => row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F3', altKey: true, bubbles: true }),
    );

    try {
      await vi.waitFor(() => expect(document.querySelector('.toast')).not.toBeNull());
      expect(document.querySelector('.toast')?.textContent).toContain("isn't available");
      expect(invokeAction).not.toHaveBeenCalled();
    } finally {
      Toast.dismissAll();
      await vi.waitFor(() => expect(document.getElementById('toast-container')).toBeNull());
    }
  });

  it('cuts a selection, dims it, and pastes the move into the active pane', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));
    const left = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const file = [...(left?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find((row) =>
      row.textContent?.includes('.env'),
    );
    file?.click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'x', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    expect(file?.classList.contains('fm-cut-entry')).toBe(true);

    root.querySelector<HTMLElement>('[data-pane-id="right"]')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe(
        'true',
      ),
    );
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'v', ctrlKey: true, bubbles: true }),
    );

    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'move',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
    await vi.waitFor(() => expect(file?.classList.contains('fm-cut-entry')).toBe(false));
  });

  it('copies the cursor entry and duplicates it when Cmd+V targets the same folder', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      clipboard: false,
      extendedAttributes: false,
      finderAliases: false,
      osFileClipboard: false,
      credentialStorage: 'session',
      freshInstall: false,
      finderTags: false,
      nativeDragOut: false,
      nativeFileIcons: false,
      nativeMenus: false,
      platformContextMenu: false,
      nativeThumbnails: false,
      openTerminal: false,
      embeddedTerminal: false,
      freeLocalSpace: false,
      platform: 'macos',
      plugins: true,
      revealInSystemFileManager: false,
      runtime: 'mock',
      semanticComponentAuthority: 'deterministicMock',
      semanticRuntimeExecutableDownload: 'simulated',
      serverAdministration: false,
      systemTrash: false,
    });
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'c', metaKey: true, bubbles: true }),
    );
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'v', metaKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'duplicate',
      sources: [{ uri: 'mock:///Applications' }],
      conflictPolicy: 'ask',
    });
  });

  it('drags a selection between panes through the operation engine', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const left = root.querySelector<HTMLElement>('[data-pane-id="left"]');
    const right = root.querySelector<HTMLElement>('[data-pane-id="right"]');
    const source = [...(left?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? [])].find(
      (candidate) => candidate.textContent?.includes('.env'),
    );
    const target = directoryRowNamed(right, 'report.pdf');
    source?.click();
    source?.dispatchEvent(new Event('dragstart', { bubbles: true }));
    target?.dispatchEvent(new Event('dragover', { bubbles: true, cancelable: true }));
    target?.dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));

    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'move',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
  });

  it('moves a directory between tree nodes through the operation engine and refreshes the sidebar', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    const originalListChildren = client.listDirectoryChildren.bind(client);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());

    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Applications')).not.toBeUndefined());
    treeRowNamed('Documents')?.querySelector<HTMLButtonElement>('.fm-tree-expand-toggle')?.click();
    await vi.waitFor(() => expect(treeRowNamed('Projects')).not.toBeUndefined());
    const source = treeRowNamed('Applications');
    const target = treeRowNamed('Documents');
    expect(source?.draggable).toBe(true);
    source?.dispatchEvent(new Event('dragstart', { bubbles: true }));
    const over = new Event('dragover', { bubbles: true, cancelable: true });
    target?.dispatchEvent(over);
    expect(over.defaultPrevented).toBe(true);
    m.redraw.sync();
    expect(treeRowNamed('Documents')?.classList.contains('fm-drop-target')).toBe(true);
    treeRowNamed('Documents')?.dispatchEvent(
      new Event('drop', { bubbles: true, cancelable: true }),
    );
    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'move',
      sources: [{ uri: 'mock:///Applications' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
    const operation = await startOperation.mock.results[0]?.value;
    const listChildren = vi.spyOn(client, 'listDirectoryChildren');
    listChildren.mockImplementation(async (location, showHidden, signal) => {
      const children = await originalListChildren(location, showHidden, signal);
      if (location.uri === 'mock:///') {
        return children.filter((child) => child.name !== 'Applications');
      }
      if (location.uri === 'mock:///Documents') {
        const rootChildren = await originalListChildren(
          { providerId: 'file', uri: 'mock:///' },
          showHidden,
          signal,
        );
        const moved = rootChildren.find((child) => child.name === 'Applications');
        if (moved === undefined) throw new Error('missing fixture directory');
        return [
          ...children,
          {
            ...moved,
            id: 'mock:///Documents/Applications',
            location: { ...moved.location, uri: 'mock:///Documents/Applications' },
          },
        ];
      }
      return children;
    });
    client.emit({
      eventId: 413,
      timestamp: '2026-08-30T12:01:01.000Z',
      payload: {
        type: 'operation.completed',
        operation: { ...operation, state: 'completed', completedAt: '2026-08-30T12:01:01.000Z' },
      },
    });
    await vi.waitFor(() =>
      expect(
        root.querySelector(`[id="fm-tree-row-${encodeURIComponent('mock:///Applications')}"]`),
      ).toBeNull(),
    );
    expect(listChildren.mock.calls.some(([location]) => location.uri === 'mock:///')).toBe(true);
    await vi.waitFor(() =>
      expect(
        root.querySelector(
          `[id="fm-tree-row-${encodeURIComponent('mock:///Documents/Applications')}"]`,
        ),
      ).not.toBeNull(),
    );
  });

  it('refreshes expanded tree folders after an operation finishes while the sidebar is closed', async () => {
    const client = new MockFileManagerClient();
    const original = client.listDirectoryChildren.bind(client);
    let moved = false;
    const listChildren = vi
      .spyOn(client, 'listDirectoryChildren')
      .mockImplementation(async (location, hidden, signal) => {
        const entries = await original(location, hidden, signal);
        return moved && location.uri === 'mock:///'
          ? entries.filter((entry) => entry.name !== 'Applications')
          : entries;
      });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Applications')).not.toBeUndefined());
    root.querySelector<HTMLButtonElement>('.fm-directory-tree-close')?.click();
    m.redraw.sync();
    const operation = await client.startOperation({
      type: 'move',
      sources: [{ providerId: 'file', uri: 'mock:///Applications' }],
      destination: { providerId: 'file', uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
    moved = true;
    client.emit({
      eventId: 414,
      timestamp: '2026-08-30T12:01:01.000Z',
      payload: {
        type: 'operation.completed',
        operation: { ...operation, state: 'completed', completedAt: '2026-08-30T12:01:01.000Z' },
      },
    });
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
    expect(listChildren).toHaveBeenCalledTimes(1);
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    await vi.waitFor(() => {
      expect(
        listChildren.mock.calls.filter(([location]) => location.uri === 'mock:///'),
      ).toHaveLength(2);
      expect(treeRowNamed('Applications')).toBeUndefined();
    });
  });

  it('copies a table entry onto a tree directory with Control and rejects a read-only destination', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    const original = client.listDirectoryChildren.bind(client);
    vi.spyOn(client, 'listDirectoryChildren').mockImplementation(async (location, hidden, signal) =>
      (await original(location, hidden, signal)).map((entry) =>
        entry.name === 'Applications' ? { ...entry, readOnly: true } : entry,
      ),
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '.env')).not.toBeUndefined());
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Documents')).not.toBeUndefined());
    const source = directoryRowNamed(root, '.env');
    source?.dispatchEvent(new Event('dragstart', { bubbles: true }));
    const invalid = new Event('dragover', { bubbles: true, cancelable: true });
    treeRowNamed('Applications')?.dispatchEvent(invalid);
    expect(invalid.defaultPrevented).toBe(false);
    const valid = new MouseEvent('dragover', { bubbles: true, cancelable: true, ctrlKey: true });
    treeRowNamed('Documents')?.dispatchEvent(valid);
    expect(valid.defaultPrevented).toBe(true);
    treeRowNamed('Documents')?.dispatchEvent(
      new MouseEvent('drop', { bubbles: true, cancelable: true, ctrlKey: true }),
    );
    await confirmRoutineOperation('Copy');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'copy',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
  });

  it('rejects a tree directory dropped into its descendant, but accepts the provider root as a destination', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Documents')).not.toBeUndefined());
    treeRowNamed('Documents')?.querySelector<HTMLButtonElement>('.fm-tree-expand-toggle')?.click();
    await vi.waitFor(() => expect(treeRowNamed('Projects')).not.toBeUndefined());
    expect(treeRowNamed('mock:///')?.draggable).not.toBe(true);
    treeRowNamed('Documents')?.dispatchEvent(new Event('dragstart', { bubbles: true }));
    const invalid = new Event('dragover', { bubbles: true, cancelable: true });
    treeRowNamed('Projects')?.dispatchEvent(invalid);
    expect(invalid.defaultPrevented).toBe(false);
    treeRowNamed('Projects')?.dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
    expect(startOperation).not.toHaveBeenCalled();
    treeRowNamed('Projects')?.dispatchEvent(new Event('dragstart', { bubbles: true }));
    const providerRoot = root.querySelector<HTMLElement>('.fm-tree-row');
    expect(providerRoot?.draggable).toBe(false);
    const overRoot = new Event('dragover', { bubbles: true, cancelable: true });
    providerRoot?.dispatchEvent(overRoot);
    expect(overRoot.defaultPrevented).toBe(true);
    providerRoot?.dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      sources: [{ uri: 'mock:///Documents/Projects' }],
      destination: { uri: 'mock:///' },
    });
  });

  it('routes a desktop pointer drag from the tree to a table directory with move feedback', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    const startNativeDrag = vi.spyOn(client, 'startNativeDrag');
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Applications')).not.toBeUndefined());
    const source = treeRowNamed('Applications');
    const target = directoryRowNamed(root, 'Documents');
    expect(source?.draggable).toBe(false);
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => target ?? null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 57,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 57 }),
    );
    expect(document.documentElement.dataset.fileDragEffect).toBe('move');
    expect(target?.classList.contains('fm-drop-target')).toBe(true);
    window.dispatchEvent(
      new PointerEvent('pointerup', { clientX: 30, clientY: 10, pointerId: 57 }),
    );
    expect(document.querySelector('.fm-file-drag-effect')).toBeNull();
    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'move',
      sources: [{ uri: 'mock:///Applications' }],
      destination: { uri: 'mock:///Documents' },
    });
    expect(startNativeDrag).not.toHaveBeenCalled();
  });

  it('hands a tree drag to the native host only after leaving the app window', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    const startNativeDrag = vi.spyOn(client, 'startNativeDrag').mockResolvedValue(undefined);
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Applications')).not.toBeUndefined());
    const source = treeRowNamed('Applications');
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 60,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 60 }),
    );
    expect(startNativeDrag).not.toHaveBeenCalled();
    window.dispatchEvent(
      new PointerEvent('pointerout', { clientX: -1, clientY: 10, pointerId: 60 }),
    );
    expect(startNativeDrag).toHaveBeenCalledWith([
      { providerId: 'file', uri: 'mock:///Applications' },
    ]);
  });

  it('routes a desktop table pointer drag to a tree directory, including copy modifiers and Escape', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '.env')).not.toBeUndefined());
    root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
    m.redraw.sync();
    root
      .querySelector<HTMLElement>('.fm-directory-tree')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await vi.waitFor(() => expect(treeRowNamed('Documents')).not.toBeUndefined());
    const source = directoryRowNamed(root, '.env');
    const target = treeRowNamed('Documents');
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => target ?? null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 58,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 58 }),
    );
    expect(document.documentElement.dataset.fileDragEffect).toBe('move');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.querySelector('.fm-file-drag-effect')).toBeNull();
    expect(startOperation).not.toHaveBeenCalled();
    const cancelledOver = new Event('dragover', { bubbles: true, cancelable: true });
    treeRowNamed('Documents')?.dispatchEvent(cancelledOver);
    expect(cancelledOver.defaultPrevented).toBe(false);
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 59,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 59, metaKey: true }),
    );
    expect(document.documentElement.dataset.fileDragEffect).toBe('copy');
    expect(target?.classList.contains('fm-drop-target')).toBe(true);
    window.dispatchEvent(
      new PointerEvent('pointerup', { clientX: 30, clientY: 10, pointerId: 59, metaKey: true }),
    );
    await confirmRoutineOperation('Copy');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'copy',
      sources: [{ uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
    });
  });

  it('hands a selection to the native drag host when that capability is available', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    let finishDrag: (() => void) | undefined;
    const startNativeDrag = vi.spyOn(client, 'startNativeDrag').mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          finishDrag = resolve;
        }),
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const source = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((candidate) =>
      candidate.textContent?.includes('.env'),
    );
    source?.click();
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 1,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 1 }),
    );
    window.dispatchEvent(
      new PointerEvent('pointerout', { clientX: -1, clientY: 10, pointerId: 1 }),
    );

    expect(startNativeDrag).toHaveBeenCalledWith([{ providerId: 'file', uri: 'mock:///.env' }]);
    const viewport = source?.closest<HTMLElement>('.fm-directory-viewport');
    await Promise.resolve();
    expect(viewport?.style.overflowY).toBe('hidden');
    finishDrag?.();
    await vi.waitFor(() => expect(viewport?.style.overflowY).toBe(''));
  });

  it('moves an in-app pointer drag without routing it through the native drag host', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    const startNativeDrag = vi.spyOn(client, 'startNativeDrag').mockResolvedValue(undefined);
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());

    const source = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((candidate) =>
      candidate.textContent?.includes('.env'),
    );
    const target = directoryRowNamed(root, 'Documents');
    source?.click();

    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => target ?? null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 1,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 1 }),
    );
    window.dispatchEvent(new PointerEvent('pointerup', { clientX: 30, clientY: 10, pointerId: 1 }));

    await confirmRoutineOperation('Move');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'move',
      sources: [{ providerId: 'file', uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
    expect(startNativeDrag).not.toHaveBeenCalled();
  });

  it('copies an in-app pointer drag when Command is held on macOS', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    const startNativeDrag = vi.spyOn(client, 'startNativeDrag').mockResolvedValue(undefined);
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'Documents')).not.toBeUndefined());

    const source = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((candidate) =>
      candidate.textContent?.includes('.env'),
    );
    const target = directoryRowNamed(root, 'Documents');
    source?.click();
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => target ?? null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 2,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', {
        clientX: 30,
        clientY: 10,
        metaKey: true,
        pointerId: 2,
      }),
    );
    expect(document.documentElement.dataset.fileDragEffect).toBe('copy');
    window.dispatchEvent(
      new PointerEvent('pointerup', {
        clientX: 30,
        clientY: 10,
        metaKey: true,
        pointerId: 2,
      }),
    );

    await confirmRoutineOperation('Copy');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'copy',
      sources: [{ providerId: 'file', uri: 'mock:///.env' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
    expect(startNativeDrag).not.toHaveBeenCalled();
  });

  it('rejects dropping an entry back into its current folder', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).not.toBeUndefined());

    const source = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((candidate) =>
      candidate.textContent?.includes('.env'),
    );
    const sourcePane = source?.closest<HTMLElement>('.fm-pane');
    const target = sourcePane?.querySelector<HTMLElement>('.fm-directory-viewport');
    source?.click();
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => target ?? null),
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 3,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 3 }),
    );
    expect(document.documentElement.dataset.fileDragEffect).toBe('none');
    window.dispatchEvent(new PointerEvent('pointerup', { clientX: 30, clientY: 10, pointerId: 3 }));

    expect(startOperation).not.toHaveBeenCalled();
  });

  it('silently cancels a native drag dropped back in its source pane, but keeps genuine drop errors dismissible', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'macos',
      runtime: 'tauri',
    });
    let nativeDropListener:
      | ((drop: {
          locations: readonly Location[];
          position: { readonly x: number; readonly y: number };
        }) => void)
      | undefined;
    vi.spyOn(client, 'subscribeNativeFileDrops').mockImplementation(async (listener) => {
      nativeDropListener = listener;
      return () => undefined;
    });
    const startNativeDrag = vi.spyOn(client, 'startNativeDrag').mockResolvedValue(undefined);
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('.env'));

    const source = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((candidate) =>
      candidate.textContent?.includes('.env'),
    );
    const target = source
      ?.closest<HTMLElement>('.fm-pane')
      ?.querySelector('.fm-directory-viewport');
    source?.click();
    const elementFromPoint = vi.fn((): Element | null => null);
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: elementFromPoint,
    });
    source?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 1,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: 30, clientY: 10, pointerId: 1 }),
    );
    window.dispatchEvent(
      new PointerEvent('pointerout', { clientX: -1, clientY: 10, pointerId: 1 }),
    );
    expect(startNativeDrag).toHaveBeenCalledOnce();
    elementFromPoint.mockReturnValue(target ?? null);
    nativeDropListener?.({
      locations: [{ providerId: 'file', uri: 'mock:///.env' }],
      position: { x: 30, y: 10 },
    });
    m.redraw.sync();
    expect(startOperation).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-clipboard-message')).toBeNull();

    elementFromPoint.mockReturnValue(directoryRowNamed(root, 'Documents') ?? null);
    nativeDropListener?.({
      locations: [{ providerId: 'file', uri: 'mock:///' }],
      position: { x: 30, y: 10 },
    });
    m.redraw.sync();
    const alert = root.querySelector('.fm-clipboard-message');
    expect(alert?.textContent).toContain('Cannot drop a location into itself');
    const dismiss = alert?.querySelector<HTMLButtonElement>('button');
    expect(dismiss?.getAttribute('aria-label')).toBe('Dismiss');
    dismiss?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-clipboard-message')).toBeNull();
  });

  it('copies a native file drop through the operation engine', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      ...(await client.getRuntimeCapabilities()),
      nativeDragOut: true,
      platform: 'windows',
      runtime: 'tauri',
    });
    let nativeDropListener:
      | ((drop: {
          locations: readonly Location[];
          position: { readonly x: number; readonly y: number };
        }) => void)
      | undefined;
    vi.spyOn(client, 'subscribeNativeFileDrops').mockImplementation(async (listener) => {
      nativeDropListener = listener;
      return () => undefined;
    });
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).not.toBeUndefined());

    const target = directoryRowNamed(root, 'report.pdf');
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: vi.fn(() => target ?? null),
    });
    nativeDropListener?.({
      locations: [{ providerId: 'local', uri: 'file:///Users/example/from-finder.txt' }],
      position: { x: 240, y: 120 },
    });

    await confirmRoutineOperation('Copy');
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
      type: 'copy',
      sources: [{ providerId: 'local', uri: 'file:///Users/example/from-finder.txt' }],
      destination: { uri: 'mock:///Documents' },
      conflictPolicy: 'ask',
    });
  });

  it('keeps runtime diagnostics out of the workspace chrome', () => {
    mountShell('mock');

    expect(root.textContent).not.toContain('File Manager');
    expect(root.textContent).not.toContain('Connection:');
    expect(root.textContent).not.toContain('mock');
  });

  it('does not render connection diagnostics in the workspace', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(root.querySelector('.fm-connection-status')).toBeNull();
  });

  it('loads operations once then updates progress from events without polling', async () => {
    const client = new MockFileManagerClient();
    const operation = await client.startOperation({
      type: 'copy',
      sources: [{ providerId: 'file', uri: 'mock:///Documents/report.pdf' }],
      destination: { providerId: 'file', uri: 'mock:///Empty' },
      conflictPolicy: 'ask',
    });
    const listOperations = vi.spyOn(client, 'listOperations');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await openOperationCentre();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="running"]')).not.toBeNull(),
    );
    client.emit({
      eventId: 11,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'operation.progress',
        operationId: operation.id,
        progress: { completedItems: 1, totalItems: 2, completedBytes: 512 },
      },
    });

    await vi.waitFor(() => expect(root.textContent).toContain('1 / 2 items'));
    expect(listOperations).toHaveBeenCalledTimes(1);
  });

  it('keeps manually dismissed operations hidden after remount and restores them on demand', async () => {
    const client = new MockFileManagerClient();
    const failed: Operation = {
      id: 'failed-copy-1',
      kind: 'copy',
      state: 'failed',
      sources: [],
      progress: { completedItems: 0, completedBytes: 0 },
      conflictPolicy: 'ask',
      createdAt: '2026-08-10T12:00:00.000Z',
    };
    vi.spyOn(client, 'listOperations').mockResolvedValue([failed]);

    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openOperationCentre();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="failed"]')).not.toBeNull(),
    );

    root
      .querySelector<HTMLButtonElement>(
        '[data-operation-id="failed-copy-1"] [data-action="dismiss"]',
      )
      ?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-operation[data-state="failed"]')).toBeNull();

    m.mount(root, null);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(root.querySelector('.fm-operation[data-state="failed"]')).toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-operation-centre-show-all')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="failed"]')).not.toBeNull(),
    );
  });

  it('restores completed undoable operations into the centre after restart', async () => {
    const client = new MockFileManagerClient();
    const undoableTrash: Operation = {
      id: 'undoable-trash-1',
      kind: 'trash',
      state: 'completed',
      sources: [],
      progress: { completedItems: 1, completedBytes: 0 },
      conflictPolicy: 'ask',
      createdAt: '2026-08-30T12:00:00.000Z',
      undo: { available: true },
    };
    vi.spyOn(client, 'listOperations').mockResolvedValue([undoableTrash]);

    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openOperationCentre();

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="completed"]')).not.toBeNull(),
    );
    expect(
      root.querySelector('[data-operation-id="undoable-trash-1"] [data-action="undo"]'),
    ).not.toBeNull();
  });

  it('replaces an undone operation with the undo job and updates its inline state', async () => {
    const client = new MockFileManagerClient();
    const undoableTrash: Operation = {
      id: 'undoable-trash-1',
      kind: 'trash',
      state: 'completed',
      sources: [
        {
          id: 'report',
          location: { providerId: 'local', uri: 'file:///Documents/report.pdf' },
        },
      ],
      progress: { completedItems: 1, completedBytes: 0 },
      conflictPolicy: 'ask',
      createdAt: '2026-08-30T12:00:00.000Z',
      completedAt: '2026-08-30T12:00:01.000Z',
      undo: { available: true },
    };
    const undo: Operation = {
      id: 'undo-trash-1',
      kind: 'undo',
      state: 'running',
      sources: undoableTrash.sources,
      progress: { completedItems: 0, totalItems: 1, completedBytes: 0 },
      conflictPolicy: 'ask',
      createdAt: '2026-08-30T12:01:00.000Z',
      startedAt: '2026-08-30T12:01:00.000Z',
      undo: { available: false, reason: 'Undo operations cannot themselves be undone.' },
      undoOf: undoableTrash.id,
    };
    vi.spyOn(client, 'listOperations').mockResolvedValue([undoableTrash]);
    vi.spyOn(client, 'undoOperation').mockResolvedValue(undo);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openOperationCentre();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="completed"]')).not.toBeNull(),
    );

    root
      .querySelector<HTMLButtonElement>(
        `[data-operation-id="${undoableTrash.id}"] [data-action="undo"]`,
      )
      ?.click();

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="running"]')?.textContent).toContain(
        'Undo',
      ),
    );
    expect(root.querySelector('.fm-operation[data-state="completed"]')).toBeNull();
    expect(root.textContent).not.toContain('Undo is in progress');
    expect(
      root.querySelector('[data-operation-id="undo-trash-1"] .fm-operation-undo-reason'),
    ).toBeNull();

    client.emit({
      eventId: 12,
      timestamp: '2026-08-30T12:01:01.000Z',
      payload: {
        type: 'operation.completed',
        operation: {
          ...undo,
          state: 'completed',
          progress: { completedItems: 1, totalItems: 1, completedBytes: 0 },
          completedAt: '2026-08-30T12:01:01.000Z',
        },
      },
    });

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="completed"]')?.textContent).toContain(
        'Undo',
      ),
    );
    expect(root.textContent).not.toContain('Undo is in progress');
    expect(
      root.querySelector('[data-operation-id="undo-trash-1"] .fm-operation-undo-reason'),
    ).toBeNull();
  });

  it('acknowledges cancel immediately while the backend request is still pending', async () => {
    const client = new MockFileManagerClient();
    const operation = await client.startOperation({
      type: 'copy',
      sources: [{ providerId: 'file', uri: 'mock:///Documents/report.pdf' }],
      destination: { providerId: 'file', uri: 'mock:///Empty' },
      conflictPolicy: 'ask',
    });
    let acknowledgeCancel: (() => void) | undefined;
    const pendingCancel = new Promise<void>((resolve) => {
      acknowledgeCancel = resolve;
    });
    const cancelOperation = vi.spyOn(client, 'cancelOperation').mockReturnValue(pendingCancel);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openOperationCentre();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="running"]')).not.toBeNull(),
    );

    root
      .querySelector<HTMLButtonElement>(
        `[data-operation-id="${operation.id}"] [data-action="cancel"]`,
      )
      ?.click();
    m.redraw.sync();

    expect(cancelOperation).toHaveBeenCalledWith(operation.id);
    expect(root.querySelector('.fm-operation[data-state="cancelling"]')).not.toBeNull();
    expect(
      root.querySelector(`[data-operation-id="${operation.id}"] [data-action="cancel"]`),
    ).toBeNull();
    acknowledgeCancel?.();
  });

  it('does not retain an unconfirmed permanent delete after cancellation', async () => {
    const client = new MockFileManagerClient();
    const operation: Operation = {
      id: 'pending-delete-1',
      kind: 'delete',
      state: 'waitingForConflictResolution',
      sources: [{ id: 'report.pdf', location: { providerId: 'file', uri: 'mock:///report.pdf' } }],
      progress: {
        completedItems: 0,
        totalItems: 1,
        completedBytes: 0,
        totalBytes: 1024,
      },
      conflictPolicy: 'ask',
      createdAt: '2026-08-30T12:00:00.000Z',
    };
    vi.spyOn(client, 'listOperations').mockResolvedValue([operation]);
    const cancelOperation = vi.spyOn(client, 'cancelOperation').mockResolvedValue();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-permanent-delete-modal')
          ?.closest('[role="dialog"]')
          ?.getAttribute('aria-hidden'),
      ).toBe('false'),
    );

    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-cancel')?.click();
    m.redraw.sync();

    expect(cancelOperation).toHaveBeenCalledWith(operation.id);
    expect(root.querySelector(`[data-operation-id="${operation.id}"]`)).toBeNull();
    expect(root.textContent).not.toContain('Delete - Cancelled');
  });

  it('presents operation conflicts and submits the selected apply-to-all decision', async () => {
    const client = new MockFileManagerClient();
    const resolveConflict = vi.spyOn(client, 'resolveConflict').mockResolvedValue();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    client.emit({
      eventId: 12,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'operation.conflict',
        operationId: 'operation-1',
        conflictId: 'conflict-1',
        message: 'report.pdf already exists',
        source: { name: 'report.pdf', kind: 'file', size: 6 },
        destination: { name: 'report.pdf', kind: 'file', size: 8 },
      },
    });

    await vi.waitFor(() => expect(root.textContent).toContain('Resolve conflict'));
    root.querySelector<HTMLElement>('.fm-conflict-dialog [role="checkbox"]')?.click();
    const rename = [...root.querySelectorAll<HTMLButtonElement>('.fm-conflict-dialog button')].find(
      (button) => button.textContent === 'Rename',
    );
    rename?.click();

    await vi.waitFor(() =>
      expect(resolveConflict).toHaveBeenCalledWith({
        operationId: 'operation-1',
        resolution: 'renameNew',
        applyToAllSimilar: true,
      }),
    );
    await vi.waitFor(() => expect(root.textContent).not.toContain('Resolve conflict'));
  });

  it('ignores old directory revisions and refetches pane snapshots after a replay gap', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const summary = (await client.listWorkspaces())[0];
    if (summary === undefined) throw new Error('mock workspace fixture missing');
    const projection = await client.openWorkspace(summary.id);
    const paneId = projection.paneOrder[0];
    if (paneId === undefined) throw new Error('mock workspace pane missing');
    const initialCalls = listDirectory.mock.calls.length;
    const getWorkspace = vi.spyOn(client, 'getWorkspace');

    client.emit({
      eventId: 9,
      timestamp: '2026-07-31T12:00:00Z',
      workspaceId: projection.id,
      payload: { type: 'workspace.renamed', revision: projection.revision, name: 'Old name' },
    });
    await Promise.resolve();
    expect(getWorkspace).not.toHaveBeenCalled();

    client.emit({
      eventId: 10,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: { type: 'entriesRemoved', revision: 0, entryIds: [] },
      },
    });
    await Promise.resolve();
    expect(listDirectory).toHaveBeenCalledTimes(initialCalls);

    client.emitResynchronise();
    await vi.waitFor(() => expect(listDirectory.mock.calls.length).toBeGreaterThan(initialCalls));
  });

  it('falls back to a full refetch when receiving a malformed entriesRemoved delta payload', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const summary = (await client.listWorkspaces())[0];
    if (summary === undefined) throw new Error('mock workspace fixture missing');
    const projection = await client.openWorkspace(summary.id);
    const paneId = projection.paneOrder[0];
    if (paneId === undefined) throw new Error('mock workspace pane missing');
    const before = listDirectory.mock.calls.length;

    client.emit({
      eventId: 13,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'directory.delta',
        paneId,
        delta: {
          type: 'entriesRemoved',
          revision: 99,
          // Simulate malformed payload from a bad producer/version skew.
          entryIds: undefined,
        } as unknown as import('../models').DirectoryDelta,
      },
    });

    await vi.waitFor(() => expect(listDirectory.mock.calls.length).toBeGreaterThan(before));
  });

  it('refreshes pane snapshots when a mutating operation reaches failed state', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const before = listDirectory.mock.calls.length;

    const op: Operation = {
      id: 'copy-with-warning-path',
      kind: 'copy',
      state: 'running',
      sources: [],
      progress: { completedItems: 1, completedBytes: 1_024 },
      conflictPolicy: 'ask',
      createdAt: '2026-08-10T12:00:00.000Z',
    };
    client.emit({
      eventId: 21,
      timestamp: '2026-08-10T12:00:00.000Z',
      payload: { type: 'operation.created', operation: op },
    });
    client.emit({
      eventId: 22,
      timestamp: '2026-08-10T12:00:00.100Z',
      payload: {
        type: 'operation.failed',
        operationId: op.id,
        code: 'destinationAlreadyExists',
        message: 'Destination already exists.',
      },
    });

    await vi.waitFor(() => expect(listDirectory.mock.calls.length).toBeGreaterThan(before));
  });

  it('switches to the other pane on Tab', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));

    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'setActivePane' }),
        undefined,
      ),
    );
  });

  it('activates a clicked pane locally before the workspace command completes', async () => {
    const client = new MockFileManagerClient({ latencyMs: 50 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    root.querySelector<HTMLElement>('[data-pane-id="right"]')?.click();
    m.redraw.sync();

    expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe('true');
  });

  it('refetches panes after confirming a conflict resolution', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    const resolveConflict = vi.spyOn(client, 'resolveConflict').mockResolvedValue();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const before = listDirectory.mock.calls.length;

    client.emit({
      eventId: 13,
      timestamp: '2026-08-10T12:00:00.000Z',
      payload: {
        type: 'operation.conflict',
        operationId: 'delete-conflict-op',
        conflictId: 'delete-conflict-1',
        message: 'Target already exists',
        source: { name: 'old-folder', kind: 'directory' },
        destination: { name: 'old-folder', kind: 'directory' },
      },
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Resolve conflict'));

    [...root.querySelectorAll<HTMLButtonElement>('.fm-conflict-dialog button')]
      .find((button) => button.textContent === 'Overwrite')
      ?.click();

    await vi.waitFor(() =>
      expect(resolveConflict).toHaveBeenCalledWith({
        operationId: 'delete-conflict-op',
        resolution: 'overwrite',
        applyToAllSimilar: false,
      }),
    );
    await vi.waitFor(() => expect(listDirectory.mock.calls.length).toBeGreaterThan(before));
  });

  it('does not expose the runtime in the workspace chrome', () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });

    expect(root.textContent).not.toContain('tauri');
    expect(root.textContent).not.toContain('mock');
  });

  it('initializes the theme manager from its oninit lifecycle hook', () => {
    const setTheme = vi.spyOn(ThemeManager, 'setTheme');
    const setUseLocalStorage = vi.spyOn(ThemeManager, 'setUseLocalStorage');

    mountShell();

    // Settings belong to the backend (§26), so browser-storage persistence is
    // switched off explicitly, and the theme is applied from the default setting.
    expect(setUseLocalStorage).toHaveBeenCalledExactlyOnceWith(false);
    expect(setTheme).toHaveBeenCalledWith('auto');
  });

  it('loads and applies backend theme, dimensions, and entry formats at bootstrap', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getSettings').mockResolvedValue({
      ...(await client.getSettings()),
      theme: 'dark',
      fontSize: 17,
      rowHeight: 39,
      dateFormat: 'iso',
      sizeFormat: 'bytes',
    });
    const setTheme = vi.spyOn(ThemeManager, 'setTheme');

    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(setTheme).toHaveBeenCalledWith('dark'));
    expect(document.documentElement.style.getPropertyValue('--fm-font-size')).toBe('17px');
    expect(document.documentElement.style.getPropertyValue('--fm-row-height')).toBe('39px');
    await vi.waitFor(() => expect(root.textContent).toContain('8,192 B'));
  });

  it('renders the theme switcher inside the appearance settings editor', async () => {
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });

    expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(false);
    await openAppearanceSettings();
    expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(true);
    expect(root.querySelector('.fm-settings-editor')?.getAttribute('role')).toBe('dialog');
    expect(themeTrigger(root)).toBeDefined();
  });

  it('wires the runtime client into semantic settings without starting an action', async () => {
    const client = new MockFileManagerClient();
    const status = vi.spyOn(client, 'getSemanticComponentStatus');
    const createOffer = vi.spyOn(client, 'createSemanticComponentInstallationOffer');
    const acceptOffer = vi.spyOn(client, 'acceptSemanticComponentInstallationOffer');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await openAppearanceSettings();
    chooseTheme('Dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    chooseTheme('System default');
    openSettingsSection('Semantic (RAG)');
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-semantic-management')?.textContent).toContain('Not installed'),
    );

    expect(status).toHaveBeenCalledTimes(2);
    expect(createOffer).not.toHaveBeenCalled();
    expect(acceptOffer).not.toHaveBeenCalled();
  });

  it('refreshes Semantic Search availability immediately after installing components', async () => {
    const client = new MockFileManagerClient();
    let installed = false;
    vi.spyOn(client, 'getKnowledgeCapabilities').mockImplementation(async () =>
      installed
        ? {
            fullText: true,
            semantic: true,
            answerGeneration: false,
          }
        : {
            fullText: false,
            semantic: false,
            answerGeneration: false,
          },
    );
    const acceptInstallation = client.acceptSemanticComponentInstallationOffer.bind(client);
    vi.spyOn(client, 'acceptSemanticComponentInstallationOffer').mockImplementation(
      async (request, signal) => {
        const status = await acceptInstallation(request, signal);
        installed = true;
        return status;
      },
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(root.querySelector('button[aria-label="Semantic Search…"]')).toBeNull();

    await openAppearanceSettings();
    openSettingsSection('Semantic (RAG)');
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-semantic-management')?.textContent).toContain('Not installed'),
    );
    expect(root.querySelector('button[aria-label="Semantic Search…"]')).toBeNull();

    const semanticButton = (label: string): HTMLButtonElement => {
      const match = [
        ...root.querySelectorAll<HTMLButtonElement>('.fm-semantic-management button'),
      ].find((candidate) => candidate.textContent?.trim() === label);
      if (!match) throw new Error(`no semantic button labelled "${label}"`);
      return match;
    };

    semanticButton('Review installation').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Installation disclosure'));
    semanticButton('Accept and install').click();

    await vi.waitFor(() =>
      expect(root.querySelector('button[aria-label="Semantic Search…"]')).not.toBeNull(),
    );
    expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(true);
  });

  it.each([
    { outcome: 'succeeded', failure: undefined },
    { outcome: 'failed', failure: new Error('Download rejected <script>') },
  ] as const)(
    'keeps the installation running after Settings closes and reports $outcome in the toolbar',
    async ({ outcome, failure }) => {
      const client = new MockFileManagerClient();
      let finishInstall: (() => void) | undefined;
      const install = vi.spyOn(client, 'acceptSemanticComponentInstallationOffer');
      install.mockImplementation(
        () =>
          new Promise((resolve, reject) => {
            finishInstall = () => {
              if (failure === undefined) {
                resolve({ installedArtifactIds: [] });
              } else {
                reject(failure);
              }
            };
          }),
      );
      m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
      await openAppearanceSettings();
      openSettingsSection('Semantic (RAG)');
      await vi.waitFor(() => expect(root.textContent).toContain('Not installed'));
      const semanticButton = (label: string): HTMLButtonElement => {
        const button = [
          ...root.querySelectorAll<HTMLButtonElement>('.fm-semantic-management button'),
        ].find((candidate) => candidate.textContent?.trim() === label);
        if (button === undefined) throw new Error(`Missing semantic button: ${label}`);
        return button;
      };
      semanticButton('Review installation').click();
      await vi.waitFor(() => expect(root.textContent).toContain('Installation disclosure'));
      semanticButton('Accept and install').click();
      await vi.waitFor(() => expect(finishInstall).toBeTypeOf('function'));

      root.querySelector<HTMLButtonElement>('.fm-settings-button')?.click();
      m.redraw.sync();
      expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(false);
      expect(root.querySelector('.fm-semantic-management')).toBeNull();
      expect(root.querySelector('.fm-semantic-install-status')?.getAttribute('aria-label')).toBe(
        'Installing…',
      );
      expect(root.querySelector('.fm-semantic-install-status svg')).not.toBeNull();
      const status = root.querySelector<HTMLButtonElement>('.fm-semantic-install-status');
      status?.click();
      m.redraw.sync();
      expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(true);
      expect(root.querySelector('.fm-semantic-install button')).toBeNull();
      root.querySelector<HTMLButtonElement>('.fm-settings-button')?.click();
      m.redraw.sync();
      expect(root.querySelector('.fm-semantic-management')).toBeNull();

      finishInstall?.();
      const selector = `.fm-semantic-install-${outcome}`;
      await vi.waitFor(() => expect(root.querySelector(selector)).not.toBeNull());
      expect(install).toHaveBeenCalledOnce();
      expect(
        root.querySelector('.fm-semantic-install-status')?.getAttribute('aria-label'),
      ).toContain(failure === undefined ? 'Installed and enabled' : 'Installation failed');
      expect(document.querySelector(`.toast${selector}`)?.textContent).toContain(
        failure === undefined ? 'Installed and enabled' : 'Download rejected <script>',
      );
      expect(document.querySelector('.toast script')).toBeNull();
    },
  );

  it('shows one disabled search control immediately while worker availability is checked', async () => {
    const client = new MockFileManagerClient();
    let resolveCapabilities:
      | ((value: { fullText: boolean; semantic: boolean; answerGeneration: boolean }) => void)
      | undefined;
    vi.spyOn(client, 'getKnowledgeCapabilities').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveCapabilities = resolve;
        }),
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    m.redraw.sync();

    const trigger = root.querySelector<HTMLButtonElement>('.fm-knowledge-search-trigger');
    expect(trigger?.disabled).toBe(true);
    expect(root.querySelector('.fm-rag-ask-trigger')).toBeNull();
    resolveCapabilities?.({ fullText: true, semantic: true, answerGeneration: false });
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-knowledge-search-trigger')?.disabled).toBe(
        false,
      ),
    );
  });

  it('offers Ask in the palette without a language model, like semantic search', async () => {
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(root.querySelector('button[aria-label="Ask your files"]')).toBeNull();

    const paletteButton = await vi.waitFor(() => {
      const button = root.querySelector<HTMLButtonElement>('button[aria-label="Command palette"]');
      expect(button).not.toBeNull();
      return button as HTMLButtonElement;
    });
    paletteButton.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-command-palette')).not.toBeNull());
    // Search does not need a model, so the command that opens it does not either; only the
    // generated answers do.
    expect(root.querySelector('.fm-command-palette')?.textContent ?? '').toContain(
      'Ask your files',
    );
  });

  it('opens Semantic Search in a transient pane tab without any generation profile', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client }),
    });

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    // Ask needs a generation profile; knowledge search must not.
    expect(root.querySelector('button[aria-label="Ask your files"]')).toBeNull();
    const trigger = await toolbarButton('Semantic Search…');
    expect(root.querySelector('.fm-rag-ask-trigger')).toBeNull();

    trigger.click();

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-knowledge-search')?.textContent).toContain('Search for:'),
    );
    expect(root.querySelector('.fm-knowledge-search-modal')).toBeNull();
    expect(root.querySelector('.fm-knowledge-search')?.textContent).not.toContain(
      'Generate answer',
    );
    expect(root.querySelector('.fm-pane-tabs')?.textContent).toContain('Semantic');
    expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'addTransientTab' }),
      undefined,
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-close[aria-label*="Semantic"]')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-knowledge-search')).toBeNull());
  });

  it('opens selected knowledge evidence in the opposite pane', async () => {
    const client = new MockFileManagerClient();
    const resolveSource = vi.spyOn(client, 'resolveKnowledgeSource');
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client }),
    });
    const trigger = await toolbarButton('Semantic Search…');
    trigger.click();
    const subject = await vi.waitFor(() => {
      const candidate = root.querySelector<HTMLTextAreaElement>('#fm-knowledge-subjects');
      expect(candidate).not.toBeNull();
      expect(candidate?.disabled).toBe(false);
      return candidate as HTMLTextAreaElement;
    });
    subject.value = 'retrieval';
    subject.dispatchEvent(new InputEvent('input', { bubbles: true }));
    subject.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }),
    );
    const source = await vi.waitFor(() => {
      const candidate = root.querySelector<HTMLButtonElement>(
        '.fm-knowledge-source-link:not(:disabled)',
      );
      expect(candidate).not.toBeNull();
      return candidate as HTMLButtonElement;
    });
    const searchPane = source.closest('.fm-pane');
    source.click();

    await vi.waitFor(() => expect(root.querySelector('.fm-file-viewer')).not.toBeNull());
    expect(resolveSource).toHaveBeenCalledWith(
      expect.objectContaining({ sourceId: expect.stringContaining('mock-knowledge-source-') }),
    );
    expect(root.querySelector('.fm-file-viewer')?.closest('.fm-pane')).not.toBe(searchPane);
    expect(root.querySelector('.fm-knowledge-search')).not.toBeNull();
  });

  it('exposes Semantic Search in the command palette with its shortcut (task 0206)', async () => {
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    root.querySelector<HTMLButtonElement>('button[aria-label="Command palette"]')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-command-palette')?.textContent).toContain('Semantic Search…'),
    );

    const entry = [
      ...root.querySelectorAll<HTMLElement>('.fm-command-palette .mm-command-palette-command'),
    ].find((candidate) => candidate.textContent?.includes('Semantic Search…'));
    expect(entry?.textContent).not.toContain('client.searchKnowledge');
    expect(entry?.querySelector('kbd')?.textContent).toBe('Ctrl+Shift+K');
  });

  it('hides Search Knowledge when no retrieval capability is reported (task 0206)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getKnowledgeCapabilities').mockResolvedValue({
      fullText: false,
      semantic: false,
      answerGeneration: false,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    expect(root.querySelector('button[aria-label="Semantic Search…"]')).toBeNull();
    root.querySelector<HTMLButtonElement>('button[aria-label="Command palette"]')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-command-palette')).not.toBeNull());
    expect(root.querySelector('.fm-command-palette')?.textContent ?? '').not.toContain(
      'Semantic Search…',
    );
  });

  it('keeps Search Knowledge hidden when only answer generation is reported (task 0208)', async () => {
    const client = new MockFileManagerClient();
    // An unqualified release build reports no retrieval at all; an optional
    // answer capability must never make the search surface visible.
    vi.spyOn(client, 'getKnowledgeCapabilities').mockResolvedValue({
      fullText: false,
      semantic: false,
      answerGeneration: true,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    expect(root.querySelector('button[aria-label="Semantic Search…"]')).toBeNull();
    root.querySelector<HTMLButtonElement>('button[aria-label="Command palette"]')?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-command-palette')).not.toBeNull());
    expect(root.querySelector('.fm-command-palette')?.textContent ?? '').not.toContain(
      'Semantic Search…',
    );
  });

  it('opens Knowledge in Search first and offers to include an unenrolled folder', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'ask-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    expect(await toolbarButton('Semantic search & Ask')).toBeInstanceOf(HTMLButtonElement);
    expect(root.querySelector('.fm-rag-ask-trigger')).toBeNull();

    root.querySelector<HTMLButtonElement>('button[aria-label="Command palette"]')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-command-palette')?.textContent).toContain('Ask your files'),
    );
    const askPaletteEntry = [
      ...root.querySelectorAll<HTMLElement>('.fm-command-palette .mm-command-palette-command'),
    ].find((entry) => entry.textContent?.includes('Ask your files'));
    expect(askPaletteEntry?.querySelector('kbd')?.textContent).toBe('Ctrl+Shift+F');
    root
      .querySelector<HTMLElement>('.fm-command-palette')
      ?.closest('.modal-container')
      ?.querySelector<HTMLElement>('.modal-overlay')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    m.redraw.sync();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(root.querySelector('.fm-knowledge-workspace')).not.toBeNull());
    expect(root.querySelector('.fm-rag-ask-modal')).toBeNull();
    expect(root.querySelector('.fm-knowledge-folder-filter .fm-tick__label')?.textContent).toBe(
      'Include folder "/" for semantic search',
    );
    root.querySelector<HTMLInputElement>('.fm-knowledge-folder-filter [role="checkbox"]')?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Include this folder?'));
    [...root.querySelectorAll<HTMLButtonElement>('.fm-semantic-enrolment-modal button')]
      .find((button) => button.textContent?.trim() === 'Cancel')
      ?.click();
    await vi.waitFor(() =>
      expect(
        root.querySelector('.fm-semantic-enrolment-modal')?.getAttribute('aria-hidden') ?? 'true',
      ).toBe('true'),
    );
    root.querySelector<HTMLInputElement>('.fm-knowledge-folder-filter [role="checkbox"]')?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Include this folder?'));
    expect(root.querySelector<HTMLInputElement>('#fm-semantic-folder-consent')).toBeNull();
    const includeButton = await vi.waitFor(() => {
      const candidate = [...root.querySelectorAll<HTMLButtonElement>('button')].find(
        (button) => button.textContent?.trim() === 'OK, index folder',
      );
      expect(candidate?.disabled).toBe(false);
      return candidate;
    });
    includeButton?.click();

    await vi.waitFor(() =>
      expect(
        root.querySelector('.fm-knowledge-folder-filter .fm-tick__label')?.textContent ?? '',
      ).not.toContain('for semantic search'),
    );
    await vi.waitFor(() =>
      expect(
        root.querySelector('.fm-semantic-enrolment-modal')?.getAttribute('aria-hidden') ?? 'true',
      ).toBe('true'),
    );
  });

  it('reveals Ask in an already-open Knowledge tab after selecting Ollama in Settings', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    (await toolbarButton('Semantic Search…')).click();
    await vi.waitFor(() => expect(root.querySelector('.fm-knowledge-workspace')).not.toBeNull());
    const configure = await vi.waitFor(() => {
      const candidate = root.querySelector<HTMLButtonElement>('.fm-knowledge-configure-answers');
      expect(candidate).not.toBeNull();
      return candidate as HTMLButtonElement;
    });
    expect(root.querySelector('#fm-knowledge-question')).toBeNull();
    configure.click();
    expect(root.querySelector('.fm-settings-editor')?.getAttribute('role')).toBe('dialog');

    const profile = await client.createLlmProfile({
      name: 'Local Ollama',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'mock-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    await client.activateLlmProfile(profile.id, false);
    root.querySelector<HTMLButtonElement>('.fm-settings-button')?.click();
    m.redraw.sync();

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-knowledge-ask-bar #fm-knowledge-question')).not.toBeNull(),
    );
    expect(root.querySelectorAll('.fm-knowledge-workspace')).toHaveLength(1);
    expect(await toolbarButton('Semantic search & Ask')).not.toBeNull();
  });

  it('focuses the existing Knowledge tab instead of creating another Ask tab', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'ask-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    (await toolbarButton('Semantic search & Ask')).click();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(root.querySelector('.fm-knowledge-workspace')).not.toBeNull());
    const tabs = (): number =>
      [...root.querySelectorAll('.fm-pane-tab')].filter((tab) =>
        tab.textContent?.includes('Semantic'),
      ).length;
    expect(tabs()).toBe(1);

    const otherPane = [...root.querySelectorAll<HTMLElement>('.fm-workspace-pane')].find(
      (pane) => pane.querySelector('.fm-knowledge-search') === null,
    );
    otherPane?.click();
    await vi.waitFor(() => expect(otherPane?.dataset.active).toBe('true'));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(tabs()).toBe(1));
    await vi.waitFor(() =>
      expect(
        root.querySelector<HTMLElement>('.fm-workspace-pane:has(.fm-knowledge-search)')?.dataset
          .active,
      ).toBe('true'),
    );
  });

  it('renders settings content when the native disclosure state opens', async () => {
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const disclosure = root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure');
    expect(disclosure).not.toBeNull();

    if (disclosure === null) throw new Error('settings disclosure was not rendered');
    disclosure.open = true;
    disclosure.dispatchEvent(new Event('toggle'));
    m.redraw.sync();

    expect(disclosure.querySelector('.fm-settings-editor-body')).not.toBeNull();
    expect(themeTrigger(disclosure)).toBeDefined();
    expect(disclosure.querySelector('.fm-settings-editor-actions')).not.toBeNull();
  });

  it('persists a changed setting and closes the dialog when Save is clicked', async () => {
    const client = new MockFileManagerClient();
    const updateSettings = vi.spyOn(client, 'updateSettings');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openAppearanceSettings();

    chooseTheme('Dark');
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    m.redraw.sync();

    await vi.waitFor(() => expect(updateSettings).toHaveBeenCalledTimes(1));
    expect(updateSettings.mock.calls[0]?.[0]?.theme).toBe('dark');
    expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(false);
    expect(document.documentElement.dataset.theme).toBe('dark');
  });

  it('applies a saved "show hidden files" change to every open tab and refetches immediately', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openAppearanceSettings();
    openSettingsSection('Files & operations');
    listDirectory.mockClear();

    const hiddenFilesLabel = [...root.querySelectorAll<HTMLElement>('label.switch-label')].find(
      (label) => label.textContent?.includes('Show hidden files'),
    );
    hiddenFilesLabel?.closest<HTMLElement>('.input-field')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    m.redraw.sync();

    // Both panes' tabs start with `showHidden: false` (mock workspace fixture) and must each be
    // patched, since hidden-file filtering happens server-side - unlike sort/quick-filter, a
    // stale client-side view can't just be re-shown locally.
    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({
          type: 'updateView',
          paneId: 'left',
          patch: { showHidden: true },
        }),
        undefined,
      ),
    );
    expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'updateView', paneId: 'right', patch: { showHidden: true } }),
      undefined,
    );
    await vi.waitFor(() =>
      expect(listDirectory).toHaveBeenCalledWith(
        expect.objectContaining({ showHidden: true }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('applies the persisted show-hidden setting to restored workspace tabs on startup', async () => {
    const client = new MockFileManagerClient();
    const savedSettings = await client.getSettings();
    vi.spyOn(client, 'getSettings').mockResolvedValue({
      ...savedSettings,
      showHiddenFiles: true,
      compactToolbar: true,
    });
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    const listDirectory = vi.spyOn(client, 'listDirectory');

    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({
          type: 'updateView',
          paneId: 'left',
          patch: { showHidden: true },
        }),
        undefined,
      ),
    );
    expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'updateView', paneId: 'right', patch: { showHidden: true } }),
      undefined,
    );
    await vi.waitFor(() =>
      expect(listDirectory).toHaveBeenCalledWith(
        expect.objectContaining({ showHidden: true }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('applies the current "show hidden files" setting to a freshly opened tab', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openAppearanceSettings();
    openSettingsSection('Files & operations');

    const hiddenFilesLabel = [...root.querySelectorAll<HTMLElement>('label.switch-label')].find(
      (label) => label.textContent?.includes('Show hidden files'),
    );
    hiddenFilesLabel?.closest<HTMLElement>('.input-field')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-settings-save')?.click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({
          type: 'updateView',
          paneId: 'left',
          patch: { showHidden: true },
        }),
        undefined,
      ),
    );
    listDirectory.mockClear();

    // New tabs are built from the pane's fixed `default_view` server-side, which never learns
    // about later `showHidden` patches to sibling tabs - without an explicit follow-up patch a
    // freshly opened tab would silently revert to hiding dotfiles.
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() =>
      expect(listDirectory).toHaveBeenCalledWith(
        expect.objectContaining({ showHidden: true }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('reverts a previewed setting and closes the dialog when Cancel is clicked', async () => {
    const client = new MockFileManagerClient();
    const updateSettings = vi.spyOn(client, 'updateSettings');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openAppearanceSettings();

    chooseTheme('Dark');
    m.redraw.sync();
    expect(document.documentElement.dataset.theme).toBe('dark');

    root.querySelector<HTMLButtonElement>('.fm-settings-cancel')?.click();
    m.redraw.sync();

    expect(updateSettings).not.toHaveBeenCalled();
    expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(false);
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
  });

  it('reverts a previewed setting when the dialog is dismissed via the close button', async () => {
    const client = new MockFileManagerClient();
    const updateSettings = vi.spyOn(client, 'updateSettings');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openAppearanceSettings();

    chooseTheme('Dark');
    m.redraw.sync();
    expect(document.documentElement.dataset.theme).toBe('dark');

    root.querySelector<HTMLButtonElement>('[aria-label="Close settings"]')?.click();
    m.redraw.sync();

    expect(updateSettings).not.toHaveBeenCalled();
    expect(root.querySelector<HTMLDetailsElement>('.fm-settings-disclosure')?.open).toBe(false);
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
  });

  it('lists discovered plugins inside the settings editor', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await openAppearanceSettings();
    openSettingsSection('Plugins');

    await vi.waitFor(() => expect(root.querySelector('.fm-plugin-row')).not.toBeNull());
    expect(root.querySelector('.fm-plugin-row strong')?.textContent).toBe('Mock Archive');
  });

  it('applies a plugin.changed event to the plugins already listed', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await openAppearanceSettings();
    openSettingsSection('Plugins');
    await vi.waitFor(() => expect(root.querySelector('.fm-plugin-row')).not.toBeNull());

    client.emit({
      eventId: 1,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'plugin.changed',
        plugin: { id: 'mock.archive', name: 'Mock Archive', version: '1.0.0', enabled: false },
      },
    });
    m.redraw.sync();

    const checkbox = root.querySelector<HTMLInputElement>('.fm-plugin-row input[type="checkbox"]');
    expect(checkbox?.checked).toBe(false);
  });

  it('refetches the full plugin list after a plugin.changed event, picking up fields the sparse event payload omits (e.g. iconTheme)', async () => {
    const client = new MockFileManagerClient();
    const listPlugins = vi.spyOn(client, 'listPlugins');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await openAppearanceSettings();
    openSettingsSection('Plugins');
    await vi.waitFor(() => expect(root.querySelector('.fm-plugin-row')).not.toBeNull());
    const callsBeforeEvent = listPlugins.mock.calls.length;

    listPlugins.mockResolvedValueOnce([
      {
        id: 'mock.archive',
        name: 'Mock Archive',
        version: '1.0.0',
        description: 'Mock plugin with a sample column.',
        enabled: true,
        iconTheme: {
          iconDefinitions: { file: { iconPath: 'icons/file.svg' } },
          fileExtensions: {},
          fileNames: {},
          mimePrefixes: {},
        },
      },
    ]);
    client.emit({
      eventId: 1,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'plugin.changed',
        plugin: { id: 'mock.archive', name: 'Mock Archive', version: '1.0.0', enabled: true },
      },
    });

    await vi.waitFor(() => expect(listPlugins.mock.calls.length).toBeGreaterThan(callsBeforeEvent));
  });

  it('reinstalls a plugin icon theme after disable-then-reenable, instead of assuming it is still installed', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getSettings').mockResolvedValue({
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
      rowHeight: 20,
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
      defaultColumns: ['core.name', 'core.size', 'core.modified'],
      columnWidths: {},
      keybindings: {},
      enabledPlugins: ['mock.archive'],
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
      iconTheme: 'mock.archive',
      checkForUpdatesAutomatically: true,
      checkForBetaUpdates: false,
      viewerInSeparateWindow: false,
      rememberFolderViews: true,
      map: DEFAULT_MAP_SETTINGS,
    });
    const iconTheme = {
      iconDefinitions: { file: { iconPath: 'icons/file.svg' } },
      fileExtensions: {},
      fileNames: {},
      mimePrefixes: {},
    };
    const enabledDescriptor = {
      id: 'mock.archive',
      name: 'Mock Archive',
      version: '1.0.0',
      description: 'Mock plugin with a sample column.',
      enabled: true,
      iconTheme,
    };
    const disabledDescriptor = {
      id: 'mock.archive',
      name: 'Mock Archive',
      version: '1.0.0',
      description: 'Mock plugin with a sample column.',
      enabled: false,
      iconTheme,
    };
    const listPlugins = vi.spyOn(client, 'listPlugins').mockResolvedValue([enabledDescriptor]);
    const pluginIconTheme = await import('../themes/plugin-icon-theme');
    const install = vi.spyOn(pluginIconTheme, 'installPluginIconTheme').mockResolvedValue();
    const restore = vi
      .spyOn(pluginIconTheme, 'restoreDefaultIconTheme')
      .mockImplementation(() => {});

    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(install).toHaveBeenCalledTimes(1));
    const restoreCallsAfterBoot = restore.mock.calls.length;

    listPlugins.mockResolvedValueOnce([disabledDescriptor]);
    client.emit({
      eventId: 1,
      timestamp: '2026-07-31T12:00:00Z',
      payload: {
        type: 'plugin.changed',
        plugin: { id: 'mock.archive', name: 'Mock Archive', version: '1.0.0', enabled: false },
      },
    });
    await vi.waitFor(() =>
      expect(restore.mock.calls.length).toBeGreaterThan(restoreCallsAfterBoot),
    );

    listPlugins.mockResolvedValueOnce([enabledDescriptor]);
    client.emit({
      eventId: 2,
      timestamp: '2026-07-31T12:00:01Z',
      payload: {
        type: 'plugin.changed',
        plugin: { id: 'mock.archive', name: 'Mock Archive', version: '1.0.0', enabled: true },
      },
    });

    await vi.waitFor(() => expect(install).toHaveBeenCalledTimes(2));
  });

  it('applies a theme change and keeps the switcher selection in step', async () => {
    const setTheme = vi.spyOn(ThemeManager, 'setTheme');

    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });
    await openAppearanceSettings();
    chooseTheme('Dark');
    m.redraw.sync();

    expect(setTheme).toHaveBeenCalledWith('dark');
    expect(themeTrigger(root)?.textContent).toBe('Dark');
  });

  it('switches light, dark and follow-system themes without remounting', async () => {
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });
    await openAppearanceSettings();

    chooseTheme('Light');
    m.redraw.sync();
    expect(document.documentElement.dataset.theme).toBe('light');

    chooseTheme('Dark');
    m.redraw.sync();
    expect(document.documentElement.dataset.theme).toBe('dark');

    chooseTheme('System default');
    m.redraw.sync();
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(root.querySelector('.fm-app-shell')).not.toBeNull();
  });

  it('keeps per-instance theme state in the factory closure', async () => {
    m.mount(root, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });
    await openAppearanceSettings();
    chooseTheme('Dark');
    m.redraw.sync();
    expect(themeTrigger(root)?.textContent).toBe('Dark');

    // A fresh mount must not inherit the previous instance's closure state.
    const second = document.createElement('div');
    document.body.appendChild(second);
    m.mount(second, {
      view: () => m(AppShell, { runtime: 'mock', client: new MockFileManagerClient() }),
    });
    await openAppearanceSettings(second);
    expect(themeTrigger(second)?.textContent).toBe('System default');

    m.mount(second, null);
    second.remove();
  });

  it('opens a file with core.open, passing its uri as a parameter (task 0061)', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined());

    const fileRow = directoryRowNamed(root, '日本語.txt');
    fileRow?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction).toHaveBeenCalledWith(
      expect.objectContaining({
        actionId: 'core.open',
        parameters: { uri: `mock:///${encodeURIComponent('日本語.txt')}` },
      }),
    );
  });

  it.each([
    ['cloud', 'OneDrive'],
    ['network', 'Mounted SMB'],
  ] as const)('navigates a discovered %s symlink inside the pane', async (kind, name) => {
    const client = new MockFileManagerClient();
    const location = { providerId: 'file', uri: 'mock:///documents-link' } as const;
    vi.spyOn(client, 'getSystemLocations').mockResolvedValue([{ name, kind, location }]);
    const navigatePane = vi.spyOn(client, 'navigatePane');
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

    await vi.waitFor(() => expect(root.textContent).toContain('documents-link'));
    const linkRow = [...root.querySelectorAll<HTMLElement>('.fm-directory-row')].find((row) =>
      row.textContent?.includes('documents-link'),
    );
    linkRow?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));

    await vi.waitFor(() =>
      expect(navigatePane).toHaveBeenCalledWith(
        expect.objectContaining({ location }),
        expect.anything(),
      ),
    );
    expect(invokeAction).not.toHaveBeenCalled();
  });

  it.each(['directory', 'file'] as const)(
    'double-clicking a symlink to a %s navigates into folders and opens files',
    async (targetKind) => {
      const client = new MockFileManagerClient();
      const resolve = client.resolveLinkTarget.bind(client);
      vi.spyOn(client, 'resolveLinkTarget').mockImplementation(async (location, signal) => ({
        ...(await resolve(location, signal)),
        kind: targetKind,
      }));
      const navigatePane = vi.spyOn(client, 'navigatePane');
      const invokeAction = vi.spyOn(client, 'invokeAction');
      m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });

      await vi.waitFor(() => expect(directoryRowNamed(root, 'documents-link')).not.toBeUndefined());
      navigatePane.mockClear();
      directoryRowNamed(root, 'documents-link')?.dispatchEvent(
        new MouseEvent('dblclick', { bubbles: true }),
      );

      if (targetKind === 'directory') {
        await vi.waitFor(() =>
          expect(navigatePane).toHaveBeenCalledWith(
            expect.objectContaining({
              location: { providerId: 'file', uri: 'mock:///documents-link' },
            }),
            expect.anything(),
          ),
        );
        expect(invokeAction).not.toHaveBeenCalled();
      } else {
        await vi.waitFor(() =>
          expect(invokeAction).toHaveBeenCalledWith(
            expect.objectContaining({ actionId: 'core.open' }),
          ),
        );
        expect(navigatePane).not.toHaveBeenCalled();
      }
    },
  );

  it('loads discovered volumes on startup and shows them in the favourites dropdown (task 0144)', async () => {
    const client = new MockFileManagerClient();
    const location = { providerId: 'file', uri: 'mock:///' } as const;
    const getVolumes = vi
      .spyOn(client, 'getVolumes')
      .mockResolvedValue([{ name: 'Macintosh HD', location }]);
    const navigatePane = vi.spyOn(client, 'navigatePane');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(getVolumes).toHaveBeenCalled());

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-volumes-locations strong')?.textContent).toBe('Volumes');
    root.querySelector<HTMLButtonElement>('.fm-volumes-locations [role="menuitem"]')?.click();

    await vi.waitFor(() =>
      expect(navigatePane).toHaveBeenCalledWith(
        expect.objectContaining({ location }),
        expect.anything(),
      ),
    );
  });

  it('shows filename-search results as a virtual directory and opens a result in its folder', async () => {
    const client = new MockFileManagerClient();
    const navigatePane = vi.spyOn(client, 'navigatePane');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('#find-files-query');
    expect(input).not.toBeNull();
    if (input === null) return;
    input.value = 'report';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() => {
      expect(
        [...root.querySelectorAll('.fm-grouped-entry .fm-entry-name')].map(
          (name) => name.textContent,
        ),
      ).toContain('report');
      expect(
        [...root.querySelectorAll('.fm-directory-group-row')].map((row) => row.textContent),
      ).toContain('/Documents');
    });
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    m.redraw.sync();
    expect(root.querySelector('.fm-find-files-body')?.textContent).toContain('Search in /');
    expect(root.querySelector('.fm-find-files-body')?.textContent).not.toContain('search://');
    root
      .querySelector<HTMLInputElement>('#find-files-query')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const rows = activePane?.querySelectorAll<HTMLElement>('.fm-grouped-entry');
    expect(activePane?.querySelector('.fm-directory-row')?.textContent).toContain('..');
    rows
      ?.item(0)
      .dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }));
    m.redraw.sync();
    const searchResultActions = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-item'),
    ];
    expect(
      searchResultActions.find(
        (button) => button.querySelector('.fm-context-menu-label')?.textContent === 'Rename',
      )?.disabled,
    ).toBe(false);
    expect(
      searchResultActions.find(
        (button) => button.querySelector('.fm-context-menu-label')?.textContent === 'Delete',
      )?.disabled,
    ).toBe(false);
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    rows?.item(0).dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));

    await vi.waitFor(() =>
      expect(navigatePane).toHaveBeenCalledWith(
        expect.objectContaining({ location: { providerId: 'file', uri: 'mock:///Documents' } }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('persists a search result favourite as a pinned saved search', async () => {
    const client = new MockFileManagerClient();
    const settings = await client.getSettings();
    await client.updateSettings({
      ...settings,
      favouriteLocations: [
        {
          label: 'Legacy search',
          location: { providerId: 'search', uri: 'search://local/expired' },
        },
      ],
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('#find-files-query');
    if (input === null) throw new Error('find files input missing');
    input.value = '*.md';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-pane-tab-title')?.textContent).toBe('*.md'),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.textContent).not.toContain('Legacy search');
    root.querySelector<HTMLButtonElement>('.fm-favourites-add-button')?.click();

    await vi.waitFor(async () => {
      expect((await client.getSettings()).savedSearches).toEqual([
        expect.objectContaining({
          name: '*.md',
          pinned: true,
          query: expect.objectContaining({
            name: expect.objectContaining({ pattern: '*.md' }),
          }),
        }),
      ]);
    });
    expect((await client.getSettings()).favouriteLocations).toEqual([]);
    expect(root.querySelector('.fm-favourites-add')).toBeNull();
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    await vi.waitFor(() => {
      expect(activePane?.querySelector('.fm-icon-favourite-star-filled')).not.toBeNull();
      expect(activePane?.querySelector('.fm-icon-favourite-star')).toBeNull();
    });
  });

  it('shows the search term in the breadcrumb/tab title and focuses/cursors the first result so ArrowDown moves the cursor', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('#find-files-query');
    if (input === null) throw new Error('input missing');
    input.value = 'e';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() =>
      // The "search: " text prefix is replaced by a search icon in the tab strip (task 0089
      // follow-up) - only the bare query text remains in the tab title's textContent.
      expect(root.querySelector('.fm-pane-tab-title')?.textContent).toBe('e'),
    );
    expect(root.querySelector('.fm-pane-tab-filename-search-icon')?.getAttribute('width')).toBe(
      '12',
    );
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    expect(
      [...(activePane?.querySelectorAll('.fm-breadcrumb-segment') ?? [])].map(
        (segment) => segment.textContent,
      ),
    ).toEqual(['Search results · e']);

    // Focus lands in the pane (not e.g. document.body) so keyboard cursor
    // navigation works immediately, without an extra click. This happens after an
    // additional microtask (navigation.navigate() resolving), so wait for it rather
    // than asserting immediately after the tab-title waitFor above resolves.
    await vi.waitFor(() => expect(document.activeElement).toBe(activePane));
    const firstCursorRow = activePane?.querySelector('.fm-cursor-row')?.textContent;
    expect(firstCursorRow).not.toBeUndefined();
    // The first result is cursored, not selected - landing on results is not a selection action
    // (matches freshly entering a real directory - see the "selects a row... with Enter" test).
    expect(activePane?.querySelector('.fm-selected-row')).toBeNull();

    document.activeElement?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }),
    );
    m.redraw.sync();
    expect(activePane?.querySelector('.fm-cursor-row')?.textContent).not.toBe(firstCursorRow);
  });

  it('removes a trashed file from a search results list', async () => {
    const client = new MockFileManagerClient();
    const startOperation = vi.spyOn(client, 'startOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'F7', altKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('#find-files-query');
    if (input === null) throw new Error('input missing');
    input.value = 'report';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    const resultRow = () =>
      root
        .querySelector<HTMLElement>('[data-active="true"] .fm-grouped-entry .fm-entry-name')
        ?.closest<HTMLElement>('.fm-directory-row');
    await vi.waitFor(() => expect(resultRow()).not.toBeUndefined());
    resultRow()?.click();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F8', bubbles: true }));

    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-permanent-delete-modal')
          ?.closest('[role="dialog"]')
          ?.getAttribute('aria-hidden'),
      ).toBe('false'),
    );
    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
    await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
    const operation = await startOperation.mock.results[0]?.value;
    if (operation === undefined) throw new Error('trash operation missing');
    client.emit({
      eventId: 10_000,
      timestamp: '2026-08-27T12:00:00Z',
      payload: {
        type: 'operation.completed',
        operation: { ...operation, state: 'completed' },
      },
    });
    await vi.waitFor(() => expect(resultRow()).toBeUndefined());
  });

  it('enters a local archive as a folder with Enter', async () => {
    const client = new MockFileManagerClient();
    const originalListDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      const snapshot = await originalListDirectory(request, signal);
      if (request.location.uri !== 'mock:///') return snapshot;
      return {
        ...snapshot,
        entries: [
          ...snapshot.entries,
          {
            id: 'archive-file',
            location: { providerId: 'local', uri: 'file:///tmp/photos.zip' },
            name: 'photos.zip',
            kind: 'file',
            hidden: false,
            readOnly: false,
            metadataRevision: 0,
          },
        ],
        totalKnownEntries: (snapshot.totalKnownEntries ?? snapshot.entries.length) + 1,
      };
    });
    const navigatePane = vi.spyOn(client, 'navigatePane').mockImplementation(async (request) => ({
      paneId: request.paneId,
      requestId: request.requestId,
      revision: 1,
      location: request.location,
      writable: true,
      entries: [],
      totalKnownEntries: 0,
      hasMore: false,
      loadingState: { type: 'loaded' },
    }));
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'photos.zip')).toBeDefined());

    const archiveRow = directoryRowNamed(root, 'photos.zip');
    archiveRow?.click();
    m.redraw.sync();
    archiveRow
      ?.closest<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() =>
      expect(navigatePane).toHaveBeenCalledWith(
        expect.objectContaining({
          location: { providerId: 'archive', uri: 'archive:///tmp/photos.zip!/' },
        }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('enters an epub file as a folder-like archive on double-click, instead of opening it externally', async () => {
    const client = new MockFileManagerClient();
    const originalListDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      const snapshot = await originalListDirectory(request, signal);
      if (request.location.uri !== 'mock:///') return snapshot;
      return {
        ...snapshot,
        entries: [
          ...snapshot.entries,
          {
            id: 'epub-file',
            location: { providerId: 'local', uri: 'file:///tmp/book.epub' },
            name: 'book.epub',
            kind: 'file',
            hidden: false,
            readOnly: false,
            metadataRevision: 0,
          },
        ],
        totalKnownEntries: (snapshot.totalKnownEntries ?? snapshot.entries.length) + 1,
      };
    });
    const navigatePane = vi.spyOn(client, 'navigatePane').mockImplementation(async (request) => ({
      paneId: request.paneId,
      requestId: request.requestId,
      revision: 1,
      location: request.location,
      writable: true,
      entries: [],
      totalKnownEntries: 0,
      hasMore: false,
      loadingState: { type: 'loaded' },
    }));
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, 'book.epub')).toBeDefined());

    const epubRow = directoryRowNamed(root, 'book.epub');
    epubRow?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));

    await vi.waitFor(() =>
      expect(navigatePane).toHaveBeenCalledWith(
        expect.objectContaining({
          location: { providerId: 'archive', uri: 'archive:///tmp/book.epub!/' },
        }),
        expect.any(AbortSignal),
      ),
    );
    expect(invokeAction).not.toHaveBeenCalledWith(
      expect.objectContaining({ actionId: 'core.open' }),
    );
  });

  it('reveals the selected entry via the context menu, passing its uri as a parameter (task 0061)', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined());

    const fileRow = directoryRowNamed(root, '日本語.txt');
    fileRow?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }),
    );
    m.redraw.sync();

    const revealButton = await contextMenuItemInTools(root, 'Reveal in File Manager');
    expect(revealButton).not.toBeUndefined();
    revealButton?.click();
    m.redraw.sync();

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction).toHaveBeenCalledWith(
      expect.objectContaining({
        actionId: 'core.revealInSystemFileManager',
        parameters: { uri: `mock:///${encodeURIComponent('日本語.txt')}` },
      }),
    );
  });

  it('reopens the menu for a different row on right-click without exposing the WebView menu', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).toBeDefined());
    await vi.waitFor(() => expect(directoryRowNamed(root, 'report.pdf')).toBeDefined());

    directoryRowNamed(root, '日本語.txt')?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 20, clientY: 20 }),
    );
    m.redraw.sync();
    const backdrop = root.querySelector<HTMLElement>('.fm-context-menu-backdrop');
    expect(backdrop?.style.pointerEvents).toBe('none');
    const second = new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 30,
      clientY: 40,
    });
    directoryRowNamed(root, 'report.pdf')?.dispatchEvent(second);
    expect(second.defaultPrevented).toBe(true);
    directoryRowNamed(root, 'report.pdf')?.closest<HTMLElement>('[role="grid"]')?.focus();
    m.redraw.sync();
    expect(document.activeElement?.getAttribute('role')).toBe('menu');
    const reveal = await contextMenuItemInTools(root, 'Reveal in File Manager');
    reveal?.click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(invokeAction).toHaveBeenCalledWith(
        expect.objectContaining({
          actionId: 'core.revealInSystemFileManager',
          parameters: { uri: 'mock:///Documents/report.pdf' },
        }),
      ),
    );
  });

  it('targets a right-clicked unmarked file for Copy, Open, and Delete without clearing marks', async () => {
    const client = new MockFileManagerClient();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    const startOperation = vi.spyOn(client, 'startOperation');
    const writeText = vi.fn().mockResolvedValue(undefined);
    const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    try {
      m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
      await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).toBeDefined());
      const marked = directoryRowNamed(root, '日本語.txt');
      marked?.click();
      marked
        ?.closest<HTMLElement>('.fm-pane')
        ?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
      m.redraw.sync();
      expect(directoryRowNamed(root, '日本語.txt')?.classList).toContain('fm-selected-row');

      const rightClickTarget = (): void => {
        directoryRowNamed(root, 'report.pdf')?.dispatchEvent(
          new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }),
        );
        m.redraw.sync();
        expect(root.querySelector('.fm-context-menu')).not.toBeNull();
        expect(directoryRowNamed(root, '日本語.txt')?.classList).toContain('fm-selected-row');
        expect(directoryRowNamed(root, 'report.pdf')?.classList).not.toContain('fm-selected-row');
        expect(directoryRowNamed(root, 'report.pdf')?.classList).toContain('fm-context-target-row');
        expect(directoryRowNamed(root, 'report.pdf')?.getAttribute('aria-selected')).toBe('false');
      };
      const menuAction = (label: string): HTMLButtonElement | undefined =>
        [...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-item')].find(
          (button) => button.querySelector('.fm-context-menu-label')?.textContent === label,
        );

      rightClickTarget();
      menuAction('Copy Full Path')?.click();
      await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith('/Documents/report.pdf'));
      m.redraw.sync();
      expect(directoryRowNamed(root, 'report.pdf')?.classList).toContain('fm-cursor-row');
      expect(directoryRowNamed(root, 'report.pdf')?.classList).not.toContain(
        'fm-context-target-row',
      );
      expect(directoryRowNamed(root, '日本語.txt')?.classList).toContain('fm-selected-row');
      const targetIndex = Number(directoryRowNamed(root, 'report.pdf')?.dataset.entryIndex);
      const nextIndex = targetIndex === 0 ? 1 : targetIndex - 1;
      directoryRowNamed(root, 'report.pdf')
        ?.closest<HTMLElement>('.fm-pane')
        ?.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: targetIndex === 0 ? 'ArrowDown' : 'ArrowUp',
            bubbles: true,
          }),
        );
      m.redraw.sync();
      expect(
        directoryRowNamed(root, 'report.pdf')
          ?.closest('.fm-pane')
          ?.querySelector('.fm-cursor-row')
          ?.getAttribute('data-entry-index'),
      ).toBe(String(nextIndex));

      rightClickTarget();
      menuAction('Open')?.click();
      await vi.waitFor(() =>
        expect(invokeAction).toHaveBeenCalledWith(
          expect.objectContaining({
            actionId: 'core.open',
            parameters: { uri: 'mock:///Documents/report.pdf' },
          }),
        ),
      );

      rightClickTarget();
      menuAction('Delete')?.click();
      await vi.waitFor(() =>
        expect(root.querySelector('.fm-permanent-delete-modal.active')).not.toBeNull(),
      );
      expect(root.querySelector('.fm-permanent-delete-modal.active')?.textContent).toContain(
        'report.pdf',
      );
      expect(root.querySelector('.fm-permanent-delete-modal.active')?.textContent).not.toContain(
        '日本語.txt',
      );
      root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
      await vi.waitFor(() => expect(startOperation).toHaveBeenCalledOnce());
      expect(startOperation.mock.calls[0]?.[0]).toMatchObject({
        sources: [{ uri: 'mock:///Documents/report.pdf' }],
      });
    } finally {
      if (clipboard !== undefined) {
        Object.defineProperty(navigator, 'clipboard', clipboard);
      } else {
        Reflect.deleteProperty(navigator, 'clipboard');
      }
    }
  });

  it('identifies an unmarked context target in an inactive pane until its menu closes', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).toBeDefined());
    const pane = directoryRowNamed(root, '日本語.txt')?.closest<HTMLElement>('.fm-workspace-pane');
    const paneId = pane?.dataset.paneId;
    expect(paneId).toBeDefined();
    directoryRowNamed(pane, '日本語.txt')?.click();
    pane
      ?.querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    const otherPane = [...root.querySelectorAll<HTMLElement>('.fm-workspace-pane')].find(
      (candidate) => candidate.dataset.paneId !== paneId,
    );
    otherPane?.click();
    m.redraw.sync();
    const inactive = root.querySelector<HTMLElement>(
      `.fm-workspace-pane[data-pane-id="${paneId}"]`,
    );
    expect(inactive?.getAttribute('data-active')).toBe('false');
    const targetRow = [
      ...(inactive?.querySelectorAll<HTMLElement>('.fm-directory-row') ?? []),
    ].find(
      (row) =>
        row.getAttribute('aria-selected') === 'false' &&
        row.querySelector('.fm-entry-name [title]')?.getAttribute('title') !== '..',
    );
    expect(targetRow).toBeDefined();
    const targetIndex = targetRow?.dataset.entryIndex;
    targetRow?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }),
    );
    m.redraw.sync();
    const target = (): HTMLElement | null | undefined =>
      inactive?.querySelector<HTMLElement>(`.fm-directory-row[data-entry-index="${targetIndex}"]`);
    expect(directoryRowNamed(inactive, '日本語.txt')?.classList).toContain('fm-selected-row');
    expect(target()?.classList).toContain('fm-context-target-row');
    expect(target()?.getAttribute('aria-selected')).toBe('false');
    root
      .querySelector<HTMLElement>('.fm-context-menu')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(target()?.classList).not.toContain('fm-context-target-row');
    expect(target()?.classList).toContain('fm-cursor-row');
    expect(directoryRowNamed(inactive, '日本語.txt')?.classList).toContain('fm-selected-row');
  });

  it('opens the macOS Services submenu from the existing selection context menu', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      clipboard: false,
      extendedAttributes: false,
      finderAliases: false,
      osFileClipboard: false,
      credentialStorage: 'session',
      freshInstall: false,
      finderTags: false,
      nativeDragOut: false,
      nativeFileIcons: false,
      nativeMenus: true,
      nativeThumbnails: false,
      openTerminal: false,
      embeddedTerminal: false,
      freeLocalSpace: false,
      platform: 'macos',
      platformContextMenu: true,
      plugins: true,
      revealInSystemFileManager: false,
      runtime: 'tauri',
      semanticComponentAuthority: 'desktopManaged',
      semanticRuntimeExecutableDownload: 'directDistribution',
      serverAdministration: false,
      systemTrash: false,
    });
    const listDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      const snapshot = await listDirectory(request, signal);
      return {
        ...snapshot,
        entries: snapshot.entries.map((entry) => ({
          ...entry,
          location: {
            providerId: 'local',
            uri: `file:///tmp/${encodeURIComponent(entry.name)}`,
          },
        })),
      };
    });
    const showPlatformContextMenu = vi.spyOn(client, 'showPlatformContextMenu');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined());

    const fileRow = directoryRowNamed(root, '日本語.txt');
    fileRow?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }),
    );
    m.redraw.sync();
    const servicesButton = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-item'),
    ].find((button) => button.textContent?.includes('Services'));
    servicesButton?.click();

    await vi.waitFor(() => expect(showPlatformContextMenu).toHaveBeenCalledOnce());
    expect(showPlatformContextMenu).toHaveBeenCalledWith([
      {
        providerId: 'local',
        uri: `file:///tmp/${encodeURIComponent('日本語.txt')}`,
      },
    ]);
  });

  it('opens a recommended application from the macOS Open With context submenu', async () => {
    const client = new MockFileManagerClient();
    const capabilities = client.getRuntimeCapabilities.bind(client);
    vi.spyOn(client, 'getRuntimeCapabilities').mockImplementation(async () => ({
      ...(await capabilities()),
      platform: 'macos',
      runtime: 'tauri',
    }));
    const listDirectory = client.listDirectory.bind(client);
    vi.spyOn(client, 'listDirectory').mockImplementation(async (request, signal) => {
      const snapshot = await listDirectory(request, signal);
      return {
        ...snapshot,
        entries: snapshot.entries.map((entry) => ({
          ...entry,
          location: {
            providerId: 'local',
            uri: `file:///tmp/${encodeURIComponent(entry.name)}`,
          },
        })),
      };
    });
    const listApps = vi
      .spyOn(client, 'listOpenWithApplications')
      .mockResolvedValue([{ name: 'Preview', path: '/Applications/Preview.app' }]);
    const open = vi.spyOn(client, 'openWithApplication').mockResolvedValue();
    const openAny = vi.spyOn(client, 'openWithAnyApplication').mockResolvedValue();
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined());

    directoryRowNamed(root, '日本語.txt')?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }),
    );
    m.redraw.sync();
    const button = [...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-item')].find(
      (item) => item.textContent?.includes('Open With'),
    );
    expect(button?.getAttribute('aria-haspopup')).toBe('menu');
    button?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Preview'));
    const location = {
      providerId: 'local',
      uri: `file:///tmp/${encodeURIComponent('日本語.txt')}`,
    };
    expect(listApps).toHaveBeenCalledWith(location);
    const preview = [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(
      (item) => item.textContent?.includes('Preview'),
    );
    preview?.click();
    expect(open).toHaveBeenCalledWith(location, '/Applications/Preview.app');
    expect(invokeAction).not.toHaveBeenCalled();

    directoryRowNamed(root, '日本語.txt')?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, clientX: 20, clientY: 20 }),
    );
    m.redraw.sync();
    [...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-item')]
      .find((item) => item.textContent?.includes('Open With'))
      ?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Other Applications'));
    [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
      .find((item) => item.textContent?.includes('Other Applications'))
      ?.click();
    expect(openAny).toHaveBeenCalledWith(location);
    expect(invokeAction).not.toHaveBeenCalled();
  });

  it('opens a terminal at the current directory via the context menu, passing its uri (task 0061)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      clipboard: false,
      extendedAttributes: false,
      finderAliases: false,
      osFileClipboard: false,
      credentialStorage: 'session',
      freshInstall: false,
      finderTags: false,
      nativeDragOut: false,
      nativeFileIcons: false,
      nativeMenus: false,
      platformContextMenu: false,
      nativeThumbnails: false,
      openTerminal: true,
      embeddedTerminal: false,
      freeLocalSpace: false,
      platform: 'linux',
      plugins: true,
      revealInSystemFileManager: false,
      runtime: 'mock',
      semanticComponentAuthority: 'deterministicMock',
      semanticRuntimeExecutableDownload: 'simulated',
      serverAdministration: false,
      systemTrash: false,
    });
    vi.spyOn(client, 'listActions').mockResolvedValue([
      {
        id: 'core.openTerminal',
        title: 'Open Terminal Here',
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
    ]);
    const invokeAction = vi.spyOn(client, 'invokeAction');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined());

    const table = root.querySelector<HTMLElement>('[role="grid"]');
    table?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 5, clientY: 5 }));
    m.redraw.sync();

    const terminalButton = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-context-menu-item'),
    ].find(
      (button) =>
        button.querySelector('.fm-context-menu-label')?.textContent === 'Open Terminal Here',
    );
    expect(terminalButton).not.toBeUndefined();
    terminalButton?.click();
    m.redraw.sync();

    await vi.waitFor(() => expect(invokeAction).toHaveBeenCalledOnce());
    expect(invokeAction).toHaveBeenCalledWith(
      expect.objectContaining({
        actionId: 'core.openTerminal',
        parameters: { uri: 'mock:///' },
      }),
    );
  });

  it('surfaces a platform action failure as a brief toast, never a persistent banner (task 0061)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'invokeAction').mockRejectedValue(
      new Error('no default application is registered for this file type'),
    );
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(directoryRowNamed(root, '日本語.txt')).not.toBeUndefined());

    const fileRow = directoryRowNamed(root, '日本語.txt');
    fileRow?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();

    try {
      await vi.waitFor(() =>
        expect(document.querySelector('.toast')?.textContent).toContain(
          'no default application is registered for this file type',
        ),
      );
      expect(root.querySelector('.fm-command-palette-error')).toBeNull();
    } finally {
      Toast.dismissAll();
      await vi.waitFor(() => expect(document.getElementById('toast-container')).toBeNull());
    }
  });

  it('opens the quick filter with Ctrl+F, filters the active pane live, and closes with Escape (task 0067)', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    const totalRows = activePane?.querySelectorAll('.fm-directory-row').length ?? 0;
    expect(totalRows).toBeGreaterThan(0);

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    const filterInput = activePane?.querySelector<HTMLInputElement>('.fm-quick-filter-input');
    expect(filterInput).not.toBeNull();
    expect(document.activeElement).toBe(filterInput);
    if (!filterInput) throw new Error('quick filter input missing');

    filterInput.value = 'doc';
    filterInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();

    expect(activePane?.querySelectorAll('.fm-directory-row')).toHaveLength(2);
    expect(activePane?.querySelector('.fm-pane-status')?.textContent).toContain(
      `2 of ${totalRows} shown`,
    );

    filterInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();

    expect(activePane?.querySelector('.fm-quick-filter-input')).toBeNull();
    expect(activePane?.querySelectorAll('.fm-directory-row')).toHaveLength(totalRows);
  });

  it('does nothing harmful when Ctrl+F repeats or an editable target already has focus (task 0067)', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    expect(activePane?.querySelectorAll('.fm-quick-filter-input')).toHaveLength(1);

    // The quick filter occupies the breadcrumb bar's own slot, so close it first to reach the
    // breadcrumb (see the pane.ts merge — the two are mutually exclusive in the same row).
    activePane
      ?.querySelector<HTMLInputElement>('.fm-quick-filter-input')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(activePane?.querySelector('.fm-quick-filter-input')).toBeNull();

    activePane
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane?.querySelector<HTMLInputElement>('.fm-path-input');
    pathInput?.focus();
    pathInput?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    expect(document.activeElement).toBe(pathInput);
    expect(activePane?.querySelector('.fm-quick-filter-input')).toBeNull();
  });

  it('replaces an in-progress path edit when the quick filter is invoked, and does not resurrect it once the filter closes (task 0067)', async () => {
    mountShell('mock');
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');

    activePane
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    expect(activePane?.querySelector('.fm-path-input')).not.toBeNull();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    const filterInput = activePane?.querySelector<HTMLInputElement>('.fm-quick-filter-input');
    expect(filterInput).not.toBeNull();
    expect(activePane?.querySelector('.fm-path-input')).toBeNull();

    filterInput?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();

    expect(activePane?.querySelector('.fm-quick-filter-input')).toBeNull();
    expect(activePane?.querySelector('.fm-path-input')).toBeNull();
    expect(activePane?.querySelector('.fm-breadcrumb-segments')).not.toBeNull();
  });

  it('persists the committed quick-filter query and restores it when the filter box reopens (task 0067)', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const activePane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const filterInput = activePane?.querySelector<HTMLInputElement>('.fm-quick-filter-input');
    if (!filterInput) throw new Error('quick filter input missing');
    filterInput.value = 'doc';
    filterInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    filterInput.dispatchEvent(new FocusEvent('blur', { bubbles: true }));
    m.redraw.sync();

    const workspaceId = (await client.listWorkspaces())[0]?.id ?? '';
    await vi.waitFor(async () => {
      const workspace = await client.getWorkspace(workspaceId);
      const pane = workspace.panesById[workspace.activePaneId];
      const tab = pane?.tabsById[pane.activeTabId];
      expect(tab?.view.quickFilter).toEqual({ query: 'doc' });
    });

    m.mount(root, null);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const reopenedPane = root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
    expect(reopenedPane?.querySelectorAll('.fm-directory-row')).toHaveLength(2);
  });
});

describe('tabs per pane (task 0069)', () => {
  function activePane(): HTMLElement | null {
    return root.querySelector<HTMLElement>('[data-active="true"] > .fm-pane');
  }

  function closeLastTabDialog(): HTMLElement | undefined {
    return [...root.querySelectorAll<HTMLElement>('[role="dialog"]')].find((dialog) =>
      dialog.textContent?.includes('only tab'),
    );
  }

  it('opens a new tab in the active pane at its current location with Ctrl+T', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(1);

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(dispatchWorkspaceCommand).toHaveBeenCalledOnce());
    expect(dispatchWorkspaceCommand.mock.calls[0]?.[0]).toMatchObject({
      type: 'addTab',
      paneId: 'left',
      location: { uri: 'mock:///' },
    });
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
  });

  it('persists a tab move between panes', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    dispatchWorkspaceCommand.mockClear();
    const source = root.querySelector<HTMLElement>('[data-pane-id="left"] [role="tab"]');
    const target = root.querySelector<HTMLElement>('[data-pane-id="right"] [role="tab"]');

    source?.dispatchEvent(new MouseEvent('pointerdown', { clientX: 0, clientY: 0, bubbles: true }));
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => target,
    });
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: 20, clientY: 20 }));
    window.dispatchEvent(new MouseEvent('pointerup', { clientX: 20, clientY: 20 }));

    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({
          type: 'moveTab',
          sourcePaneId: 'left',
          tabId: 'left-tab',
          targetPaneId: 'right',
          targetIndex: 0,
        }),
        undefined,
      ),
    );
    await vi.waitFor(() =>
      expect(root.querySelectorAll('[data-pane-id="right"] [role="tab"]')).toHaveLength(2),
    );
    expect(root.querySelectorAll('[data-pane-id="left"] [role="tab"]')).toHaveLength(1);
  });

  it('removes deleted nodes from disk usage and adjusts ancestor totals', () => {
    const rootNode = {
      name: 'home',
      location: { providerId: 'file', uri: 'file:///home' },
      kind: 'directory' as const,
      logicalBytes: 110,
      physicalBytes: 100,
      collapsed: false,
      children: [
        {
          name: '.olmx',
          location: { providerId: 'file', uri: 'file:///home/.olmx' },
          kind: 'directory' as const,
          logicalBytes: 90,
          physicalBytes: 80,
          collapsed: true,
          children: [],
        },
        {
          name: 'Documents',
          location: { providerId: 'file', uri: 'file:///home/Documents' },
          kind: 'directory' as const,
          logicalBytes: 10,
          physicalBytes: 10,
          collapsed: false,
          children: [],
        },
      ],
    };

    const next = removeDiskUsageNodes(rootNode, new Set(['file:///home/.olmx']));

    expect(next?.children.map((child) => child.name)).toEqual(['Documents']);
    expect(next?.logicalBytes).toBe(20);
    expect(next?.physicalBytes).toBe(20);
  });

  it.each([
    ['left', 'right'],
    ['right', 'left'],
  ] as const)(
    'opens disk usage from %s in %s and drills into the source pane',
    async (sourcePaneId, treemapPaneId) => {
      const client = new MockFileManagerClient();
      const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
      const scanDiskUsage = vi.spyOn(client, 'scanDiskUsage');
      const navigatePane = vi.spyOn(client, 'navigatePane');
      const sourceUri = sourcePaneId === 'left' ? 'mock:///' : 'mock:///Documents';
      const childName = sourcePaneId === 'left' ? 'Documents' : 'Projects';
      const childUri = sourcePaneId === 'left' ? 'mock:///Documents' : 'mock:///Documents/Projects';
      m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
      await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
      if (sourcePaneId === 'right') {
        root.querySelector<HTMLElement>('[data-pane-id="right"] .fm-pane')?.click();
        await vi.waitFor(() =>
          expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe(
            'true',
          ),
        );
      }

      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
      );

      await vi.waitFor(() =>
        expect(scanDiskUsage).toHaveBeenCalledWith(
          {
            workspaceId: expect.any(String),
            scanId: expect.any(String),
            location: { providerId: 'file', uri: sourceUri },
            expandRoot: false,
          },
          expect.any(AbortSignal),
        ),
      );
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({
          type: 'addTransientTab',
          paneId: treemapPaneId,
          location: { providerId: 'file', uri: sourceUri },
        }),
        undefined,
      );
      await vi.waitFor(() =>
        expect(
          root.querySelector(`[data-pane-id="${treemapPaneId}"] .fm-disk-usage-body`),
        ).not.toBeNull(),
      );
      await vi.waitFor(() =>
        expect(
          root.querySelector(`[data-pane-id="${treemapPaneId}"]`)?.getAttribute('data-active'),
        ).toBe('true'),
      );
      expect(root.querySelectorAll(`[data-pane-id="${treemapPaneId}"] [role="tab"]`)).toHaveLength(
        2,
      );
      expect(root.querySelectorAll(`[data-pane-id="${sourcePaneId}"] [role="tab"]`)).toHaveLength(
        1,
      );
      expect(
        directoryRowNamed(root.querySelector(`[data-pane-id="${sourcePaneId}"]`), childName),
      ).toBeDefined();
      const treemapTab = root.querySelector(
        `[data-pane-id="${treemapPaneId}"] [role="tab"][aria-selected="true"]`,
      );

      root
        .querySelector(`[data-pane-id="${treemapPaneId}"]`)
        ?.querySelector<HTMLButtonElement>(`.fm-disk-usage-item-open[aria-label$=": ${childName}"]`)
        ?.click();

      await vi.waitFor(() =>
        expect(navigatePane).toHaveBeenCalledWith(
          expect.objectContaining({
            paneId: sourcePaneId,
            location: { providerId: 'file', uri: childUri },
          }),
          expect.any(AbortSignal),
        ),
      );
      await vi.waitFor(async () =>
        expect(
          (await client.getWorkspace('mock-workspace-1')).panesById[sourcePaneId]?.tabsById[
            sourcePaneId === 'left' ? 'left-tab' : 'right-tab'
          ]?.location.uri,
        ).toBe(childUri),
      );
      expect(
        root.querySelector(`[data-pane-id="${treemapPaneId}"] [role="tab"][aria-selected="true"]`),
      ).toBe(treemapTab);
      expect(
        root.querySelector(`[data-pane-id="${treemapPaneId}"] .fm-disk-usage-body`),
      ).not.toBeNull();
    },
  );

  it('selects a treemap file in the original pane without closing the treemap', async () => {
    const client = new MockFileManagerClient();
    const navigatePane = vi.spyOn(client, 'navigatePane');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    root.querySelector<HTMLElement>('[data-pane-id="right"] .fm-pane')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('[data-pane-id="right"]')?.getAttribute('data-active')).toBe(
        'true',
      ),
    );
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(root.querySelector('[data-pane-id="left"] .fm-disk-usage-body')).not.toBeNull(),
    );
    await vi.waitFor(async () =>
      expect((await client.getWorkspace('mock-workspace-1')).activePaneId).toBe('left'),
    );
    root
      .querySelector<HTMLButtonElement>(
        '[data-pane-id="left"] .fm-disk-usage-item-activate[aria-label^="report.pdf,"]',
      )
      ?.click();

    await vi.waitFor(() =>
      expect(navigatePane).toHaveBeenCalledWith(
        expect.objectContaining({
          paneId: 'right',
          location: { providerId: 'file', uri: 'mock:///Documents' },
        }),
        expect.any(AbortSignal),
      ),
    );
    await vi.waitFor(() =>
      expect(
        directoryRowNamed(
          root.querySelector('[data-pane-id="right"]'),
          'report.pdf',
        )?.classList.contains('fm-cursor-row'),
      ).toBe(true),
    );
    expect(root.querySelector('[data-pane-id="left"] .fm-disk-usage-body')).not.toBeNull();
    expect(
      root.querySelector('[data-pane-id="left"] [role="tab"][aria-selected="true"]')?.textContent,
    ).toContain('Disk usage');
  });

  it('does not scan or replace either directory when the transient-tab revision is stale', async () => {
    const client = new MockFileManagerClient();
    const realDispatch = client.dispatchWorkspaceCommand.bind(client);
    const dispatch = vi.spyOn(client, 'dispatchWorkspaceCommand');
    const scan = vi.spyOn(client, 'scanDiskUsage');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const getWorkspace = vi.spyOn(client, 'getWorkspace');
    dispatch.mockImplementation((command, signal) =>
      command.type === 'addTransientTab'
        ? Promise.reject(
            new ApiError(409, {
              code: 'workspaceRevisionConflict',
              message: 'stale workspace revision',
            }),
          )
        : realDispatch(command, signal),
    );

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(dispatch).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'addTransientTab', paneId: 'right' }),
        undefined,
      ),
    );
    const tabCommandCall = dispatch.mock.calls.findIndex(
      ([command]) => command.type === 'addTransientTab',
    );
    await expect(dispatch.mock.results[tabCommandCall]?.value).rejects.toMatchObject({
      code: 'workspaceRevisionConflict',
    });
    await vi.waitFor(() =>
      expect(getWorkspace).toHaveBeenCalledWith('mock-workspace-1', undefined),
    );
    expect(
      dispatch.mock.calls.filter(([command]) => command.type === 'addTransientTab'),
    ).toHaveLength(1);
    expect(scan).not.toHaveBeenCalled();
    expect(root.querySelectorAll('[data-pane-id="right"] [role="tab"]')).toHaveLength(1);
    expect(root.querySelectorAll('[data-pane-id="left"] [role="tab"]')).toHaveLength(1);
  });

  it('cancels backend work when a disk-usage scan is stopped', async () => {
    const client = new MockFileManagerClient();
    const scanDiskUsage = vi
      .spyOn(client, 'scanDiskUsage')
      .mockImplementation(() => new Promise(() => undefined));
    const cancelDiskUsage = vi.spyOn(client, 'cancelDiskUsage').mockResolvedValue(undefined);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(scanDiskUsage).toHaveBeenCalledOnce());
    const scanId = scanDiskUsage.mock.calls[0]?.[0].scanId;
    activePane()?.querySelector<HTMLButtonElement>('.fm-disk-usage-status button')?.click();

    await vi.waitFor(() => expect(cancelDiskUsage).toHaveBeenCalledWith(scanId));
    await vi.waitFor(() => expect(activePane()?.textContent).toContain('Scan of mock: stopped.'));
  });

  it('cancels backend work when an active disk-usage tab is closed', async () => {
    const client = new MockFileManagerClient();
    const scanDiskUsage = vi
      .spyOn(client, 'scanDiskUsage')
      .mockImplementation(() => new Promise(() => undefined));
    const cancelDiskUsage = vi.spyOn(client, 'cancelDiskUsage').mockResolvedValue(undefined);
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(scanDiskUsage).toHaveBeenCalledOnce());
    const scanId = scanDiskUsage.mock.calls[0]?.[0].scanId;
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(cancelDiskUsage).toHaveBeenCalledWith(scanId));
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(1));
    expect(
      activePane()?.querySelector('[role="tab"][aria-selected="true"]')?.textContent,
    ).toContain('Documents');
    expect(activePane()?.querySelector('.fm-disk-usage-view')).toBeNull();
    expect(root.querySelectorAll('[data-pane-id="left"] [role="tab"]')).toHaveLength(1);
  });

  it('keeps partial disk-usage results visible when the scan later fails', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'scanDiskUsage').mockImplementation((request) => {
      client.emit({
        eventId: 98,
        timestamp: '2026-08-28T09:00:00Z',
        workspaceId: request.workspaceId,
        payload: {
          type: 'diskUsage.progress',
          scanId: request.scanId,
          tree: encodeDiskUsageTree({
            name: '/',
            location: request.location,
            kind: 'directory',
            logicalBytes: 80,
            physicalBytes: 80,
            collapsed: false,
            children: [
              {
                name: '.olmx',
                location: { providerId: 'file', uri: 'mock:///.olmx' },
                kind: 'directory',
                logicalBytes: 80,
                physicalBytes: 80,
                collapsed: true,
                children: [],
              },
            ],
          }),
          unreadableEntries: 0,
          unreadable: [],
          scannedEntries: 12,
          isComplete: false,
        },
      });
      client.emit({
        eventId: 99,
        timestamp: '2026-08-28T09:00:01Z',
        workspaceId: request.workspaceId,
        payload: {
          type: 'diskUsage.failed',
          scanId: request.scanId,
          code: 'permissionDenied',
          message: 'Scanner worker stopped unexpectedly',
        },
      });
      return Promise.resolve();
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
    );

    await vi.waitFor(() =>
      expect(activePane()?.querySelector('.fm-disk-usage-failure')?.textContent).toContain(
        'Permission denied.',
      ),
    );
    expect(activePane()?.querySelector('.fm-disk-usage-body')).not.toBeNull();
    expect(activePane()?.textContent).toContain('.olmx');
    expect(activePane()?.querySelector('.fm-disk-usage-progress')).toBeNull();
  });

  it('rescans a collapsed disk-usage block when its Expand action is used', async () => {
    const client = new MockFileManagerClient();
    const collapsedLocation = { providerId: 'file', uri: 'mock:///node_modules' };
    const collapsed = {
      name: 'node_modules',
      location: collapsedLocation,
      kind: 'directory' as const,
      logicalBytes: 80,
      physicalBytes: 80,
      collapsed: true,
      children: [],
    };
    const scanDiskUsage = vi
      .spyOn(client, 'scanDiskUsage')
      .mockImplementationOnce((request) => {
        client.emit({
          eventId: 97,
          timestamp: '2026-08-28T08:59:59Z',
          workspaceId: request.workspaceId,
          payload: {
            type: 'diskUsage.progress',
            scanId: request.scanId,
            tree: encodeDiskUsageTree({
              name: '/',
              location: { providerId: 'file', uri: 'mock:///' },
              kind: 'directory',
              logicalBytes: 80,
              physicalBytes: 80,
              collapsed: false,
              children: [collapsed],
            }),
            unreadableEntries: 2,
            unreadable: [],
            scannedEntries: 10,
            isComplete: true,
          },
        });
        return Promise.resolve();
      })
      .mockImplementationOnce((request) => {
        const result = {
          root: {
            ...collapsed,
            logicalBytes: 100,
            physicalBytes: 100,
            collapsed: false,
          },
          unreadableEntries: 3,
        };
        client.emit({
          eventId: 99,
          timestamp: '2026-08-28T09:00:00Z',
          workspaceId: request.workspaceId,
          payload: {
            type: 'diskUsage.progress',
            scanId: request.scanId,
            tree: encodeDiskUsageTree(result.root),
            unreadableEntries: 3,
            unreadable: [],
            scannedEntries: 12,
            isComplete: true,
          },
        });
        return Promise.reject(new Error('late transport failure'));
      });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(activePane()?.querySelector('.fm-disk-usage-body')).not.toBeNull(),
    );

    activePane()?.querySelector<HTMLButtonElement>('.fm-disk-usage-item-activate')?.click();

    await vi.waitFor(() => expect(scanDiskUsage).toHaveBeenCalledTimes(2));
    expect(scanDiskUsage.mock.calls[1]?.[0]).toMatchObject({
      location: collapsedLocation,
      expandRoot: true,
    });
    await vi.waitFor(() =>
      expect(activePane()?.querySelector('.fm-disk-usage-statusbar')?.textContent).toContain(
        '100 B',
      ),
    );
    const toolbar = activePane()?.querySelector('.fm-disk-usage-statusbar');
    expect(
      activePane()?.querySelector('.fm-disk-usage-header .fm-breadcrumb-segment')?.textContent,
    ).toBe('/');
    expect(toolbar?.textContent).toContain('100 B');
    expect(toolbar?.querySelector('.fm-disk-usage-warning')?.textContent).toContain('2');

    const expansionRequest = scanDiskUsage.mock.calls[1]?.[0];
    if (expansionRequest === undefined) throw new Error('missing expansion request');
    client.emit({
      eventId: 100,
      timestamp: '2026-08-28T09:00:01Z',
      workspaceId: expansionRequest.workspaceId,
      payload: {
        type: 'diskUsage.progress',
        scanId: expansionRequest.scanId,
        tree: encodeDiskUsageTree({
          ...collapsed,
          logicalBytes: 120,
          physicalBytes: 120,
          collapsed: false,
        }),
        unreadableEntries: 4,
        unreadable: [],
        scannedEntries: 14,
        isComplete: false,
      },
    });
    m.redraw.sync();

    expect(toolbar?.textContent).toContain('100 B');
    expect(toolbar?.querySelector('.fm-disk-usage-progress')).toBeNull();
  });

  it('closes the active tab with Ctrl+W directly when another tab remains', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(1));
    expect(closeLastTabDialog()?.getAttribute('aria-hidden') ?? 'true').toBe('true');
  });

  it('gates closing a pane down to zero tabs behind confirmation with Ctrl+W', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(1);

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();

    expect(closeLastTabDialog()?.getAttribute('aria-hidden')).toBe('false');
    expect(dispatchWorkspaceCommand).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: 'closeTab' }),
      undefined,
    );

    [...(closeLastTabDialog()?.querySelectorAll('button') ?? [])]
      .find((button) => button.textContent === 'Close tab')
      ?.click();

    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'closeTab', paneId: 'left' }),
        undefined,
      ),
    );
  });

  it('cancelling the close-last-tab dialog leaves the tab open', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true }),
    );
    m.redraw.sync();
    [...(closeLastTabDialog()?.querySelectorAll('button') ?? [])]
      .find((button) => button.textContent === 'Cancel')
      ?.click();
    m.redraw.sync();

    expect(closeLastTabDialog()?.getAttribute('aria-hidden') ?? 'true').toBe('true');
    expect(dispatchWorkspaceCommand).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: 'closeTab' }),
      undefined,
    );
  });

  it('cycles tabs with Ctrl+Tab / Ctrl+Shift+Tab and jumps to a tab with Ctrl+2', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    function selectedTabIndex(): number {
      return [...(activePane()?.querySelectorAll<HTMLElement>('[role="tab"]') ?? [])].findIndex(
        (tab) => tab.getAttribute('aria-selected') === 'true',
      );
    }

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));
    dispatchWorkspaceCommand.mockClear();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'activateTab', paneId: 'left' }),
        undefined,
      ),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));

    dispatchWorkspaceCommand.mockClear();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'activateTab', paneId: 'left' }),
        undefined,
      ),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));

    dispatchWorkspaceCommand.mockClear();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: '1', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'activateTab', paneId: 'left' }),
        undefined,
      ),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));
  });

  it('refreshes the activated tab directory in the background when switching back with Ctrl+Tab', async () => {
    const client = new MockFileManagerClient();
    const listDirectory = vi.spyOn(client, 'listDirectory');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    function selectedTabIndex(): number {
      return [...(activePane()?.querySelectorAll<HTMLElement>('[role="tab"]') ?? [])].findIndex(
        (tab) => tab.getAttribute('aria-selected') === 'true',
      );
    }

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));

    listDirectory.mockClear();
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));
    await vi.waitFor(() =>
      expect(listDirectory).toHaveBeenCalledWith(
        expect.objectContaining({ location: expect.objectContaining({ uri: 'mock:///' }) }),
        expect.any(AbortSignal),
      ),
    );
  });

  it('cycles tabs with literal Ctrl+Tab on macOS instead of switching panes (Cmd+Tab is OS-reserved)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getRuntimeCapabilities').mockResolvedValue({
      clipboard: false,
      extendedAttributes: false,
      finderAliases: false,
      osFileClipboard: false,
      credentialStorage: 'session',
      freshInstall: false,
      finderTags: false,
      nativeDragOut: false,
      nativeFileIcons: false,
      nativeMenus: false,
      platformContextMenu: false,
      nativeThumbnails: false,
      openTerminal: false,
      embeddedTerminal: false,
      freeLocalSpace: false,
      platform: 'macos',
      plugins: true,
      revealInSystemFileManager: false,
      runtime: 'mock',
      semanticComponentAuthority: 'deterministicMock',
      semanticRuntimeExecutableDownload: 'simulated',
      serverAdministration: false,
      systemTrash: false,
    });
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', metaKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
    dispatchWorkspaceCommand.mockClear();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'activateTab', paneId: 'left' }),
        undefined,
      ),
    );
    expect(dispatchWorkspaceCommand).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: 'setActivePane' }),
      undefined,
    );
  });

  it('keeps the pane populated after Ctrl+Tab away and back while End is still loading pages', async () => {
    // Regression test: pressing End on a directory with more pages than are loaded starts a
    // background `loadAllPages` fetch. If the user switches tabs (Ctrl+Tab) before it settles,
    // that background load must stay pinned to the tab it was started for — not silently follow
    // whichever tab becomes active — otherwise the original tab's entries and cursor end up
    // corrupted with data computed for the wrong tab once the fetch resolves.
    const client = new MockFileManagerClient({ pageSize: 100, latencyMs: 20 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    function selectedTabIndex(): number {
      return [...(activePane()?.querySelectorAll<HTMLElement>('[role="tab"]') ?? [])].findIndex(
        (tab) => tab.getAttribute('aria-selected') === 'true',
      );
    }

    activePane()
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane()?.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === undefined || pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane()?.textContent).toContain('generated-0000000'));

    // Open a second tab (Ctrl+Tab needs somewhere to switch to), then switch back to the first.
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));
    await vi.waitFor(() => expect(activePane()?.textContent).toContain('generated-0000000'));

    // Start loading every remaining page (each page fetch delayed by `latencyMs`), then switch
    // away and back before those background fetches settle.
    activePane()?.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));

    // The background load may or may not have finished loading every page (switching away stops
    // it, per the loop's own tab-pinning check), but tab 1's pane must never end up empty or
    // showing data computed for tab 2's location — that is the corruption bug this test guards.
    expect(activePane()?.querySelectorAll('.fm-directory-row').length).toBeGreaterThan(0);
    expect(activePane()?.textContent).toContain('generated-');
  });

  it('reuses a fully-loaded tab snapshot instead of truncating it back to the first page on Ctrl+Tab away and back', async () => {
    // Regression test: task 0069's acceptance criteria says switching tabs must reuse the
    // previous snapshot "if still valid", not unconditionally refetch. A prior bug had
    // `activateTab` always call `navigation.load()` on reactivation, which replaced an
    // already-fully-loaded large directory's entries with just a freshly refetched first page,
    // while leaving the cursor pointed at an entry (e.g. the true last entry, selected via End)
    // that no longer existed in the truncated array — visually emptying the pane even though the
    // footer still reported that entry as selected.
    const client = new MockFileManagerClient({ pageSize: 100, latencyMs: 5 });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    function selectedTabIndex(): number {
      return [...(activePane()?.querySelectorAll<HTMLElement>('[role="tab"]') ?? [])].findIndex(
        (tab) => tab.getAttribute('aria-selected') === 'true',
      );
    }

    activePane()
      ?.querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const pathInput = activePane()?.querySelector<HTMLInputElement>('.fm-path-input');
    if (pathInput === undefined || pathInput === null) throw new Error('path input missing');
    pathInput.value = '/large/1000';
    pathInput.dispatchEvent(new InputEvent('input', { bubbles: true }));
    pathInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(activePane()?.textContent).toContain('generated-0000000'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));
    await vi.waitFor(() => expect(activePane()?.textContent).toContain('generated-0000000'));

    // Press End and wait for every page to actually finish loading this time.
    activePane()?.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    await vi.waitFor(
      () =>
        expect(activePane()?.querySelector('.fm-cursor-row')?.textContent).toContain(
          'generated-0000999',
        ),
      { timeout: 10_000 },
    );
    const lastRowBefore = activePane()?.querySelector('.fm-cursor-row')?.textContent;
    expect(lastRowBefore).toContain('generated-0000999');

    // Switch away and back — the tab was already fully loaded, so this must reuse that snapshot.
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(1));
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(selectedTabIndex()).toBe(0));

    // The cursor row must still be visible on the true last entry — not silently truncated back
    // down to the first fetched page with an orphaned cursor and a blank-looking viewport.
    const cursorRow = activePane()?.querySelector('.fm-cursor-row');
    expect(cursorRow).not.toBeNull();
    expect(cursorRow?.textContent).toContain('generated-0000999');
    expect(activePane()?.querySelectorAll('.fm-directory-row').length).toBeGreaterThan(0);
  });

  it('reopens the most recently closed tab with Ctrl+Shift+T', async () => {
    const client = new MockFileManagerClient();
    const dispatchWorkspaceCommand = vi.spyOn(client, 'dispatchWorkspaceCommand');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(1));
    dispatchWorkspaceCommand.mockClear();

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 't', ctrlKey: true, shiftKey: true, bubbles: true }),
    );

    await vi.waitFor(() =>
      expect(dispatchWorkspaceCommand).toHaveBeenCalledWith(
        expect.objectContaining({
          type: 'addTab',
          paneId: 'left',
          location: { providerId: 'file', uri: 'mock:///' },
        }),
        undefined,
      ),
    );
    await vi.waitFor(() => expect(activePane()?.querySelectorAll('[role="tab"]')).toHaveLength(2));
  });
});

describe('workspace management (task 0084)', () => {
  function row(container: HTMLElement, workspaceId: string): HTMLElement | null {
    return container.querySelector<HTMLElement>(`[data-workspace-id="${workspaceId}"]`);
  }

  it('lists persisted workspaces in the switcher and switches the active one', async () => {
    const client = new MockFileManagerClient();
    const first = await client.createWorkspace({ name: 'Alpha' });
    const second = await client.createWorkspace({ name: 'Bravo' });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    await openWorkspaceSwitcher();

    expect(root.textContent).toContain('Alpha');
    expect(root.textContent).toContain('Bravo');
    expect(row(root, first.id)?.getAttribute('data-active')).toBe('true');

    row(root, second.id)?.querySelector<HTMLElement>('.fm-workspace-switcher-name')?.click();

    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-workspace-switcher-button')
          ?.closest('.fm-tooltip')
          ?.getAttribute('data-tooltip'),
      ).toBe('Workspace switcher, current workspace: Bravo'),
    );
    await vi.waitFor(() => expect(row(root, second.id)?.getAttribute('data-active')).toBe('true'));
  });

  it('closes the workspace switcher when clicking outside it', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    await openWorkspaceSwitcher();

    expect(root.querySelector<HTMLDetailsElement>('.fm-workspace-disclosure')?.open).toBe(true);
    root
      .querySelector<HTMLElement>('.fm-workspace-switcher-backdrop')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector<HTMLDetailsElement>('.fm-workspace-disclosure')?.open).toBe(false);
  });

  it('creates a new workspace and activates it immediately', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    await openWorkspaceSwitcher();
    const before = await client.listWorkspaces();

    root.querySelector<HTMLButtonElement>('.fm-workspace-create-button')?.click();

    await vi.waitFor(async () =>
      expect((await client.listWorkspaces()).length).toBe(before.length + 1),
    );
    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-workspace-switcher-button')
          ?.closest('.fm-tooltip')
          ?.getAttribute('data-tooltip'),
      ).toBe('Workspace switcher, current workspace: Default'),
    );
  });

  it('renames the active workspace and updates the toolbar label', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const workspaceId = (await client.listWorkspaces())[0]?.id;
    if (workspaceId === undefined) throw new Error('no workspace to rename');
    await openWorkspaceSwitcher();

    row(root, workspaceId)
      ?.querySelector<HTMLButtonElement>('.fm-workspace-rename-button')
      ?.click();
    m.redraw.sync();
    const input = row(root, workspaceId)?.querySelector<HTMLInputElement>('input[type="text"]');
    if (input === null || input === undefined) throw new Error('rename input missing');
    input.value = 'Renamed workspace';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    row(root, workspaceId)
      ?.querySelector<HTMLFormElement>('.fm-workspace-rename-form')
      ?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));

    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-workspace-switcher-button')
          ?.closest('.fm-tooltip')
          ?.getAttribute('data-tooltip'),
      ).toBe('Workspace switcher, current workspace: Renamed workspace'),
    );
  });

  it('deletes a workspace after confirmation and never strands the app without an active workspace', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const workspaceId = (await client.listWorkspaces())[0]?.id;
    if (workspaceId === undefined) throw new Error('no workspace to delete');
    await openWorkspaceSwitcher();

    row(root, workspaceId)
      ?.querySelector<HTMLButtonElement>('.fm-workspace-delete-button')
      ?.click();
    m.redraw.sync();
    [...root.querySelectorAll('button')].find((button) => button.textContent === 'Delete')?.click();

    await vi.waitFor(async () => {
      const summaries = await client.listWorkspaces();
      expect(summaries.find((summary) => summary.id === workspaceId)).toBeUndefined();
    });
    // Recovers by creating a fresh default workspace rather than stranding the app.
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    expect(root.querySelector('.fm-workspace-loading')).toBeNull();
  });

  it('leaves a running operation untouched when switching workspaces', async () => {
    const client = new MockFileManagerClient();
    await client.createWorkspace({ name: 'Alpha' });
    const second = await client.createWorkspace({ name: 'Bravo' });
    await client.startOperation({
      type: 'copy',
      sources: [{ providerId: 'file', uri: 'mock:///Documents/report.pdf' }],
      destination: { providerId: 'file', uri: 'mock:///Empty' },
      conflictPolicy: 'ask',
    });
    const cancelOperation = vi.spyOn(client, 'cancelOperation');
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await openOperationCentre();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-operation[data-state="running"]')).not.toBeNull(),
    );
    await openWorkspaceSwitcher();

    row(root, second.id)?.querySelector<HTMLElement>('.fm-workspace-switcher-name')?.click();

    await vi.waitFor(() =>
      expect(
        root
          .querySelector('.fm-workspace-switcher-button')
          ?.closest('.fm-tooltip')
          ?.getAttribute('data-tooltip'),
      ).toBe('Workspace switcher, current workspace: Bravo'),
    );
    await openOperationCentre();
    expect(root.querySelector('.fm-operation[data-state="running"]')).not.toBeNull();
    expect(cancelOperation).not.toHaveBeenCalled();
  });

  it('refreshes the switcher when another session creates, renames, and deletes a workspace', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));

    const created = await client.createWorkspace({ name: 'Remote workspace' });
    client.emit({
      eventId: 101,
      timestamp: '2026-08-03T00:00:00Z',
      workspaceId: created.id,
      payload: { type: 'workspace.created', revision: created.revision },
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Remote workspace'));

    const renamed = await client.renameWorkspace(created.id, 'Renamed remotely', created.revision);
    client.emit({
      eventId: 102,
      timestamp: '2026-08-03T00:00:00Z',
      workspaceId: created.id,
      payload: { type: 'workspace.renamed', revision: renamed.revision, name: 'Renamed remotely' },
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Renamed remotely'));

    await client.deleteWorkspace(created.id, renamed.revision);
    client.emit({
      eventId: 103,
      timestamp: '2026-08-03T00:00:00Z',
      workspaceId: created.id,
      payload: { type: 'workspace.deleted', revision: renamed.revision + 1 },
    });
    await vi.waitFor(() => expect(root.textContent).not.toContain('Renamed remotely'));
  });

  it('surfaces a rename revision conflict without silently discarding the edit', async () => {
    const client = new MockFileManagerClient({
      failures: {
        dispatchWorkspaceCommand: new ApiError(409, {
          code: 'workspaceRevisionConflict',
          message: 'stale workspace revision',
        }),
      },
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const workspaceId = (await client.listWorkspaces())[0]?.id;
    if (workspaceId === undefined) throw new Error('no workspace to rename');
    await openWorkspaceSwitcher();

    row(root, workspaceId)
      ?.querySelector<HTMLButtonElement>('.fm-workspace-rename-button')
      ?.click();
    m.redraw.sync();
    const input = row(root, workspaceId)?.querySelector<HTMLInputElement>('input[type="text"]');
    if (input === null || input === undefined) throw new Error('rename input missing');
    input.value = 'New name';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    row(root, workspaceId)
      ?.querySelector<HTMLFormElement>('.fm-workspace-rename-form')
      ?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));

    await vi.waitFor(() => expect(root.textContent).toContain('changed elsewhere'));
    const unchanged = await client.getWorkspace(workspaceId);
    expect(unchanged.name).not.toBe('New name');
  });

  it('surfaces a delete revision conflict without deleting the workspace', async () => {
    const client = new MockFileManagerClient({
      failures: {
        deleteWorkspace: new ApiError(409, {
          code: 'workspaceRevisionConflict',
          message: 'stale workspace revision',
        }),
      },
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
    const workspaceId = (await client.listWorkspaces())[0]?.id;
    if (workspaceId === undefined) throw new Error('no workspace to delete');
    await openWorkspaceSwitcher();

    row(root, workspaceId)
      ?.querySelector<HTMLButtonElement>('.fm-workspace-delete-button')
      ?.click();
    m.redraw.sync();
    [...root.querySelectorAll('button')].find((button) => button.textContent === 'Delete')?.click();

    await vi.waitFor(() => expect(root.textContent).toContain('changed elsewhere'));
    const summaries = await client.listWorkspaces();
    expect(summaries.find((summary) => summary.id === workspaceId)).toBeDefined();
  });
});
