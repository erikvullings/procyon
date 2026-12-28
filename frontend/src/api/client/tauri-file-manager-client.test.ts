import { afterEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.fn();
const onDragDropEvent = vi.fn();
const setTitle = vi.fn();
const setBackgroundColor = vi.fn();
const setTheme = vi.fn();
const openUrl = vi.fn();
const getVersion = vi.fn();

class MockChannel<T> {
  constructor(public onmessage: (message: T) => void) {}
}

vi.mock('@tauri-apps/api/app', () => ({
  getVersion: () => getVersion(),
}));
vi.mock('@tauri-apps/api/core', () => ({
  Channel: MockChannel,
  invoke: (...args: unknown[]) => invoke(...args),
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${encodeURIComponent(path)}`,
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ setTitle, setBackgroundColor, setTheme }),
}));
// OS drops must be subscribed on the webview: on macOS Tauri emits them only to the webview
// target, which a window-level `onDragDropEvent` never receives (task 0062 B1).
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({ onDragDropEvent }),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({
  openUrl: (...args: unknown[]) => openUrl(...args),
}));

const { TauriFileManagerClient } = await import('./tauri-file-manager-client');

/** One knowledge search request, shared by the cancellation tests. */
function knowledgeRequest(requestId: string) {
  return {
    requestId,
    draft: { about: ['retrieval'], needs: [], related: [], scopes: [] },
    scope: {
      workspaceId: 'workspace-a',
      kind: 'entireLibrary' as const,
      folder: null,
      enrolledRootIds: [],
      semanticSourceIds: [],
    },
    mode: 'fullText' as const,
    options: null,
  };
}

function fixtureCapabilities() {
  return {
    clipboard: true,
    extendedAttributes: false,
    finderAliases: false,
    osFileClipboard: false,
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
    plugins: false,
    revealInSystemFileManager: true,
    runtime: 'tauri',
    semanticComponentAuthority: 'desktopManaged',
    semanticRuntimeExecutableDownload: 'directDistribution',
    serverAdministration: false,
    systemTrash: true,
  };
}

afterEach(() => {
  invoke.mockReset();
  onDragDropEvent.mockReset();
  openUrl.mockReset();
  getVersion.mockReset();
});

describe('TauriFileManagerClient', () => {
  it('sends draft model-limit discovery through the native command', async () => {
    const request = {
      name: 'Local',
      preset: 'mlxServe' as const,
      baseUrl: 'http://127.0.0.1:11234',
      deployment: null,
      apiVersion: null,
      model: 'model-a',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate' as const,
        customHeaders: {},
      },
      capabilities: ['chatCompletions' as const],
      redactFilenames: false,
    };
    const limits = {
      contextWindow: null,
      maximumAnswerTokens: 8_192,
      contextWindowCap: 1_048_576,
      maximumAnswerTokensCap: 16_384,
    };
    invoke.mockResolvedValue(limits);

    await expect(
      new TauriFileManagerClient().discoverLlmProfileDraftModelLimits(request),
    ).resolves.toEqual(limits);
    expect(invoke).toHaveBeenCalledWith('discover_llm_profile_draft_model_limits', { request });
  });

  it('passes panel placement, theme, and visibility only through trusted host commands', async () => {
    invoke.mockResolvedValue(undefined);
    const client = new TauriFileManagerClient();
    const location = { providerId: 'local', uri: 'file:///drawing.svg' };
    const bounds = { x: 20, y: 40, width: 400, height: 300 };

    await client.openPluginPanel('procyon.svgo', 'procyon.svgo.open', location, bounds, 'dark');
    await client.setPluginPanelVisible('plugin-spa-1', false);
    await client.setPluginPanelTheme('plugin-spa-1', 'light');
    await client.closePluginPanel('plugin-spa-1');

    expect(invoke.mock.calls).toEqual([
      [
        'open_plugin_panel',
        {
          request: {
            pluginId: 'procyon.svgo',
            actionId: 'procyon.svgo.open',
            location,
            bounds,
            theme: 'dark',
          },
        },
      ],
      ['set_plugin_panel_visible', { label: 'plugin-spa-1', visible: false }],
      ['set_plugin_panel_theme', { label: 'plugin-spa-1', theme: 'light' }],
      ['close_plugin_panel', { label: 'plugin-spa-1' }],
    ]);
  });

  it('serves media through the procyon-media scheme with the location encoded in the path', async () => {
    const url = await new TauriFileManagerClient().mediaUrl({
      providerId: 'local',
      uri: 'file:///a b.mp3',
    });

    expect(url.startsWith('procyon-media://localhost/')).toBe(true);
    expect(JSON.parse(decodeURIComponent(url.slice('procyon-media://localhost/'.length)))).toEqual({
      providerId: 'local',
      uri: 'file:///a b.mp3',
    });
  });

  it('sets the native window title and document title', async () => {
    setTitle.mockResolvedValue(undefined);

    await new TauriFileManagerClient().windowHost.setWindowTitle('Main · docs — Procyon');

    expect(setTitle).toHaveBeenCalledWith('Main · docs — Procyon');
    expect(document.title).toBe('Main · docs — Procyon');
  });

  it('applies window chrome through the window API and caption command', async () => {
    setBackgroundColor.mockResolvedValue(undefined);
    setTheme.mockResolvedValue(undefined);
    invoke.mockResolvedValue(undefined);

    await new TauriFileManagerClient().windowHost.setWindowChrome({
      background: '#101010',
      foreground: '#eeeeee',
      theme: null,
    });

    expect(setBackgroundColor).toHaveBeenCalledWith('#101010');
    expect(setTheme).toHaveBeenCalledWith(null);
    expect(invoke).toHaveBeenCalledWith('set_caption_colours', {
      background: '#101010',
      foreground: '#eeeeee',
    });
  });

  it('opens external URLs with the host opener', async () => {
    openUrl.mockResolvedValue(undefined);
    const client = new TauriFileManagerClient();

    await client.openExternalUrl('https://example.com/read');

    expect(openUrl).toHaveBeenCalledWith('https://example.com/read');
  });

  it('checks, downloads, installs, and restarts through the desktop host updater', async () => {
    invoke.mockImplementation((command: string, args?: { onEvent?: MockChannel<unknown> }) => {
      if (command === 'check_app_update') {
        return Promise.resolve({
          currentVersion: '0.1.5',
          version: '0.1.6',
          body: 'Update notes',
        });
      }
      if (command === 'relaunch_app') return Promise.resolve();
      if (command === 'install_app_update') {
        const send = args?.onEvent?.onmessage;
        send?.({ event: 'Started', data: { contentLength: 100 } });
        send?.({ event: 'Progress', data: { chunkLength: 40 } });
        send?.({ event: 'Finished' });
        return Promise.resolve();
      }
      return Promise.reject(new Error(`unexpected command: ${command}`));
    });
    const progress = vi.fn();
    const client = new TauriFileManagerClient();

    await expect(client.checkForAppUpdate()).resolves.toEqual({
      currentVersion: '0.1.5',
      latestVersion: '0.1.6',
      update: { currentVersion: '0.1.5', version: '0.1.6', body: 'Update notes' },
    });
    await client.installAppUpdate(progress);

    expect(client.supportsAppUpdates).toBe(true);
    expect(invoke).toHaveBeenCalledWith('check_app_update', { includeBeta: false });
    expect(progress.mock.calls.map(([event]) => event)).toEqual([
      { event: 'started', contentLength: 100 },
      { event: 'progress', chunkLength: 40 },
      { event: 'finished' },
    ]);
    expect(invoke).toHaveBeenLastCalledWith('relaunch_app');
  });

  it('removes application data through the desktop host', async () => {
    invoke.mockResolvedValue(undefined);
    const client = new TauriFileManagerClient();

    await client.removeApplicationData();

    expect(client.supportsAppDataRemoval).toBe(true);
    expect(invoke).toHaveBeenCalledWith('remove_application_data');
  });
  it('reports the installed and online versions when no update is offered', async () => {
    invoke.mockImplementation((command: string) =>
      Promise.resolve(command === 'check_app_update' ? null : '0.6.0'),
    );
    getVersion.mockResolvedValue('0.6.0');
    const client = new TauriFileManagerClient();

    await expect(client.getAppVersion()).resolves.toBe('0.6.0');
    await expect(client.checkForAppUpdate()).resolves.toEqual({
      currentVersion: '0.6.0',
      latestVersion: '0.6.0',
    });
    expect(invoke).toHaveBeenCalledWith('get_app_update_channel_version', { includeBeta: false });
  });

  it('asks the host to include beta releases when the beta channel is enabled', async () => {
    invoke.mockResolvedValue(null);
    getVersion.mockResolvedValue('0.6.0');

    await new TauriFileManagerClient().checkForAppUpdate(undefined, { includeBeta: true });

    expect(invoke).toHaveBeenCalledWith('check_app_update', { includeBeta: true });
    expect(invoke).toHaveBeenCalledWith('get_app_update_channel_version', { includeBeta: true });
  });

  it('propagates Ask cancellation to the desktop host', async () => {
    let rejectPreview: ((reason: Error) => void) | undefined;
    invoke.mockImplementation((command: string) => {
      if (command === 'preview_rag') {
        return new Promise((_resolve, reject) => {
          rejectPreview = reject;
        });
      }
      if (command === 'cancel_rag') {
        rejectPreview?.(new Error('cancelled'));
        return Promise.resolve();
      }
      return Promise.reject(new Error(`unexpected command: ${command}`));
    });
    const controller = new AbortController();
    const preview = new TauriFileManagerClient().previewRag(
      {
        profileId: 'profile-a',
        question: 'Compare alpha and beta',
        retrievalStrategy: 'multiQuery',
        scope: {
          enrolledRootIds: ['root-a'],
          folder: null,
          kind: 'entireLibrary',
          label: 'Library',
          selectedFiles: [],
          semanticSourceIds: [],
          workspaceId: 'workspace-a',
        },
      },
      controller.signal,
    );

    controller.abort();

    await expect(preview).rejects.toMatchObject({ name: 'AbortError' });
    const operationId = invoke.mock.calls[0]?.[1]?.operationId;
    expect(operationId).toEqual(expect.any(String));
    expect(invoke).toHaveBeenNthCalledWith(2, 'cancel_rag', { operationId });
  });

  it('tells the desktop host to drop a thumbnail whose request was aborted', async () => {
    let rejectThumbnail: ((reason: Error) => void) | undefined;
    invoke.mockImplementation((command: string) => {
      if (command === 'get_thumbnail') {
        return new Promise((_resolve, reject) => {
          rejectThumbnail = reject;
        });
      }
      rejectThumbnail?.(new Error('cancelled'));
      return Promise.resolve();
    });
    const controller = new AbortController();
    const thumbnail = new TauriFileManagerClient().getThumbnail(
      'file:///tmp/clip.mp4',
      'medium',
      controller.signal,
    );

    controller.abort();

    await expect(thumbnail).resolves.toBeUndefined();
    const requestId = invoke.mock.calls[0]?.[1]?.requestId;
    expect(requestId).toEqual(expect.any(String));
    expect(invoke).toHaveBeenNthCalledWith(2, 'cancel_thumbnail', { requestId });
  });

  it('reads an image rendition as bytes, with a request the host can drop', async () => {
    invoke.mockResolvedValue(new Uint8Array([1, 2, 3]).buffer);

    await expect(
      new TauriFileManagerClient().getImageRendition(
        { providerId: 'local', uri: 'file:///tmp/a.psd' },
        { format: 'jpeg', maxPx: 2048 },
      ),
    ).resolves.toEqual(new Uint8Array([1, 2, 3]));
    expect(invoke).toHaveBeenCalledWith('get_image_rendition', {
      uri: 'file:///tmp/a.psd',
      maxPx: 2048,
      format: 'jpeg',
      requestId: expect.any(String),
    });
  });

  it("propagates knowledge search cancellation with the caller's own request id", async () => {
    let rejectSearch: ((reason: Error) => void) | undefined;
    invoke.mockImplementation((command: string) => {
      if (command === 'execute_knowledge_search') {
        return new Promise((_resolve, reject) => {
          rejectSearch = reject;
        });
      }
      if (command === 'cancel_knowledge_search') {
        rejectSearch?.(new Error('cancelled'));
        return Promise.resolve();
      }
      return Promise.reject(new Error(`unexpected command: ${command}`));
    });
    const controller = new AbortController();
    const request = {
      requestId: 'knowledge-request-a',
      draft: {
        about: ['hybrid retrieval'],
        needs: ['definition' as const],
        related: [],
        scopes: [],
      },
      scope: {
        workspaceId: 'workspace-a',
        kind: 'entireLibrary' as const,
        folder: null,
        enrolledRootIds: [],
        semanticSourceIds: [],
      },
      mode: 'hybrid' as const,
      options: null,
    };
    const search = new TauriFileManagerClient().executeKnowledgeSearch(request, controller.signal);

    controller.abort();

    await expect(search).rejects.toMatchObject({ name: 'AbortError' });
    expect(invoke).toHaveBeenNthCalledWith(1, 'execute_knowledge_search', { request });
    expect(invoke).toHaveBeenNthCalledWith(2, 'cancel_knowledge_search', {
      request: { requestId: 'knowledge-request-a' },
    });
  });

  it('rejects immediately when the knowledge search signal is already aborted', async () => {
    invoke.mockResolvedValue({});
    const controller = new AbortController();
    controller.abort();

    await expect(
      new TauriFileManagerClient().executeKnowledgeSearch(
        {
          requestId: 'knowledge-request-b',
          draft: { about: ['retrieval'], needs: [], related: [], scopes: [] },
          scope: {
            workspaceId: 'workspace-a',
            kind: 'entireLibrary',
            folder: null,
            enrolledRootIds: [],
            semanticSourceIds: [],
          },
          mode: 'fullText',
          options: null,
        },
        controller.signal,
      ),
    ).rejects.toMatchObject({ name: 'AbortError' });
    expect(invoke).not.toHaveBeenCalled();
  });

  it('still rejects with AbortError when the desktop search completes after the abort', async () => {
    let resolveSearch: ((value: unknown) => void) | undefined;
    invoke.mockImplementation((command: string) => {
      if (command === 'execute_knowledge_search') {
        return new Promise((resolve) => {
          resolveSearch = resolve;
        });
      }
      return Promise.resolve();
    });
    const controller = new AbortController();
    const search = new TauriFileManagerClient().executeKnowledgeSearch(
      knowledgeRequest('knowledge-request-late'),
      controller.signal,
    );

    controller.abort();
    resolveSearch?.({ requestId: 'knowledge-request-late' });

    await expect(search).rejects.toMatchObject({ name: 'AbortError' });
  });

  it('rejects with AbortError even when the host refuses the cancellation', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    invoke.mockImplementation((command: string) => {
      if (command === 'execute_knowledge_search') return new Promise(() => undefined);
      return Promise.reject(new Error('cancel failed'));
    });
    const controller = new AbortController();
    const search = new TauriFileManagerClient().executeKnowledgeSearch(
      knowledgeRequest('knowledge-request-stuck'),
      controller.signal,
    );

    controller.abort();

    // The invocation itself never settles: the abort has to win the race.
    await expect(search).rejects.toMatchObject({ name: 'AbortError' });
    await vi.waitFor(() => expect(warn).toHaveBeenCalled());
  });

  it('resolves normally when nothing aborted the knowledge search', async () => {
    invoke.mockResolvedValue({ requestId: 'knowledge-request-ok' });
    const controller = new AbortController();

    await expect(
      new TauriFileManagerClient().executeKnowledgeSearch(
        knowledgeRequest('knowledge-request-ok'),
        controller.signal,
      ),
    ).resolves.toMatchObject({ requestId: 'knowledge-request-ok' });
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it('routes every other knowledge call to its dedicated desktop command', async () => {
    invoke.mockResolvedValue({});
    const client = new TauriFileManagerClient();

    await client.getKnowledgeCapabilities();
    await client.listKnowledgeRoots({ workspaceId: 'workspace-a' });
    await client.parseKnowledgeQuery({ text: 'about: retrieval' });
    await client.cancelKnowledgeSearch({ requestId: 'knowledge-request-c' });
    await client.resolveKnowledgeSource({ workspaceId: 'workspace-a', sourceId: 'source-a' });

    expect(invoke).toHaveBeenNthCalledWith(1, 'get_knowledge_capabilities');
    expect(invoke).toHaveBeenNthCalledWith(2, 'list_knowledge_roots', {
      request: { workspaceId: 'workspace-a' },
    });
    expect(invoke).toHaveBeenNthCalledWith(3, 'parse_knowledge_query', {
      request: { text: 'about: retrieval' },
    });
    expect(invoke).toHaveBeenNthCalledWith(4, 'cancel_knowledge_search', {
      request: { requestId: 'knowledge-request-c' },
    });
    expect(invoke).toHaveBeenNthCalledWith(5, 'resolve_knowledge_source', {
      request: { workspaceId: 'workspace-a', sourceId: 'source-a' },
    });
  });

  it('uses the dedicated desktop OCR commands without forwarding executable paths', async () => {
    invoke.mockResolvedValue({});
    const client = new TauriFileManagerClient();
    const file = {
      rootId: 'root-1',
      location: { providerId: 'local', uri: 'file:///Documents/scan.pdf' },
    };

    await client.getSemanticOcrStatus();
    await client.setSemanticOcrConsent(true);
    await client.setSemanticOcrReplaceOriginal(true);
    await client.startSemanticOcrRemediation({ scope: 'oneFile', file });
    await client.cancelSemanticOcrRemediation('job-1');

    expect(invoke).toHaveBeenNthCalledWith(1, 'get_semantic_ocr_status');
    expect(invoke).toHaveBeenNthCalledWith(2, 'set_semantic_ocr_consent', {
      request: { enabled: true },
    });
    expect(invoke).toHaveBeenNthCalledWith(3, 'set_semantic_ocr_replace_original', {
      request: { enabled: true },
    });
    expect(invoke).toHaveBeenNthCalledWith(4, 'start_semantic_ocr_remediation', {
      request: { scope: 'oneFile', file },
    });
    expect(invoke).toHaveBeenNthCalledWith(5, 'cancel_semantic_ocr_remediation', {
      request: { jobId: 'job-1' },
    });
    expect(JSON.stringify(invoke.mock.calls)).not.toContain('executable');
  });

  describe('operation transport', () => {
    it('maps the Tauri operation discriminator to the frontend kind', async () => {
      invoke.mockResolvedValue([
        {
          id: 'operation-1',
          type: 'trash',
          state: 'completed',
          sources: [
            {
              id: 'entry-1',
              location: { providerId: 'local', uri: 'file:///Documents/report.pdf' },
            },
          ],
          destination: null,
          progress: { completedItems: 1, completedBytes: 0 },
          conflictPolicy: 'ask',
          createdAt: '2026-08-31T15:00:00Z',
          startedAt: '2026-08-31T15:00:01Z',
          completedAt: '2026-08-31T15:00:02Z',
          queuePosition: null,
          resultSummary: 'Moved 1 item to Trash.',
          errors: [],
          undo: { available: true, reason: null, operationId: null },
          undoOf: null,
        },
      ]);

      const [operation] = await new TauriFileManagerClient().listOperations();

      expect(operation).toMatchObject({
        kind: 'trash',
        completedAt: '2026-08-31T15:00:02Z',
        result: { message: 'Moved 1 item to Trash.' },
        undo: { available: true },
      });
      expect(operation).not.toHaveProperty('type');
    });
  });

  describe('settings transport', () => {
    it('normalizes optional saved-search collections omitted from Tauri JSON', async () => {
      invoke.mockResolvedValue({
        multiRenamePresets: [],
        savedSearches: [
          {
            id: 'search-1',
            name: 'Documents',
            pinned: true,
            query: {
              schemaVersion: 1,
              scope: { locations: [], recurse: true, showHidden: false },
            },
          },
        ],
        favouriteLocations: [],
        recentLocationsByWorkspace: {},
      });

      const settings = await new TauriFileManagerClient().getSettings();

      expect(settings.savedSearches[0]?.query).toMatchObject({
        entryKinds: [],
        mimeTypes: [],
        gitStatuses: [],
        tags: [],
        metadata: {},
      });
      expect(invoke).toHaveBeenCalledWith('get_settings');
    });
  });

  describe('plugin previews', () => {
    it('invokes the preview command with the plugin id and wrapped location', async () => {
      const location = { providerId: 'local', uri: 'file:///tmp/a.torrent' };
      const result = { kind: 'text', body: 'x', truncated: true };
      vi.mocked(invoke).mockResolvedValueOnce(result);

      await expect(
        new TauriFileManagerClient().renderPluginPreview('example.preview', location),
      ).resolves.toEqual(result);
      expect(invoke).toHaveBeenCalledWith('render_plugin_preview', {
        pluginId: 'example.preview',
        request: { location },
      });
    });
  });

  describe('OneDrive authorization', () => {
    it('begins through IPC and opens Microsoft in the system browser', async () => {
      const response = {
        attemptId: 'attempt-1',
        authorizationUrl: 'https://login.microsoftonline.com/common/oauth2/v2.0/authorize',
      };
      invoke.mockResolvedValue(response);
      openUrl.mockResolvedValue(undefined);
      const client = new TauriFileManagerClient();

      await expect(client.beginOneDriveAuthorization('connection-1')).resolves.toEqual(response);
      expect(invoke).toHaveBeenCalledWith('begin_onedrive_authorization', {
        connectionId: 'connection-1',
      });
      expect(openUrl).toHaveBeenCalledWith(response.authorizationUrl);
    });

    it('polls and cancels through matching IPC commands', async () => {
      const attempt = { id: 'attempt-1', status: { state: 'pending' as const } };
      invoke
        .mockResolvedValueOnce(attempt)
        .mockResolvedValueOnce({ ...attempt, status: { state: 'cancelled' as const } });
      const client = new TauriFileManagerClient();

      await expect(client.getOneDriveAuthorizationAttempt('attempt-1')).resolves.toEqual(attempt);
      await expect(client.cancelOneDriveAuthorization('attempt-1')).resolves.toEqual({
        ...attempt,
        status: { state: 'cancelled' },
      });
      expect(invoke).toHaveBeenNthCalledWith(1, 'get_onedrive_authorization_attempt', {
        attemptId: 'attempt-1',
      });
      expect(invoke).toHaveBeenNthCalledWith(2, 'cancel_onedrive_authorization', {
        attemptId: 'attempt-1',
      });
    });

    it('rejects an authorization URL outside the expected Microsoft endpoint', async () => {
      invoke.mockResolvedValue({
        attemptId: 'attempt-1',
        authorizationUrl: 'https://example.test/phishing',
      });

      await expect(
        new TauriFileManagerClient().beginOneDriveAuthorization('connection-1'),
      ).rejects.toThrow('Microsoft authorization URL');
      expect(openUrl).not.toHaveBeenCalled();
    });
  });

  describe('OS file clipboard', () => {
    it('publishes and reads file references through the desktop commands', async () => {
      const client = new TauriFileManagerClient();
      const locations = [{ providerId: 'local', uri: 'file:///Users/example/report.pdf' }];
      invoke.mockResolvedValueOnce(true).mockResolvedValueOnce(locations);

      await expect(client.writeOsClipboardFiles(locations)).resolves.toBe(true);
      await expect(client.readOsClipboardFiles()).resolves.toEqual(locations);

      expect(invoke).toHaveBeenNthCalledWith(1, 'write_os_clipboard_files', { locations });
      expect(invoke).toHaveBeenNthCalledWith(2, 'read_os_clipboard_files');
    });
  });

  describe('startNativeDrag', () => {
    it('starts a native file drag with the selected locations', async () => {
      invoke.mockResolvedValue(undefined);
      const client = new TauriFileManagerClient();
      const locations = [
        { providerId: 'local', uri: 'file:///Users/example/report.pdf' },
        { providerId: 'local', uri: 'file:///Users/example/photos' },
      ] as const;

      await client.startNativeDrag(locations);

      expect(invoke).toHaveBeenCalledWith('start_native_drag', { locations });
    });

    describe('showPlatformContextMenu', () => {
      it('opens the native Services or Send To submenu for the selected locations', async () => {
        invoke.mockResolvedValue(undefined);
        const client = new TauriFileManagerClient();
        const locations = [
          { providerId: 'local', uri: 'file:///Users/example/report.pdf' },
          { providerId: 'local', uri: 'file:///Users/example/photos' },
        ] as const;

        await client.showPlatformContextMenu(locations);

        expect(invoke).toHaveBeenCalledWith('show_platform_context_menu', { locations });
      });
    });
  });

  describe('subscribeNativeFileDrops', () => {
    it('converts dropped OS paths to locations before notifying the app', async () => {
      const unlisten = vi.fn();
      let handler: ((event: { payload: object }) => Promise<void>) | undefined;
      onDragDropEvent.mockImplementation((candidate) => {
        handler = candidate;
        return Promise.resolve(unlisten);
      });
      invoke.mockResolvedValue([{ providerId: 'local', uri: 'file:///Users/example/report.pdf' }]);
      const listener = vi.fn();

      await new TauriFileManagerClient().subscribeNativeFileDrops(listener);
      await handler?.({
        payload: {
          type: 'drop',
          paths: ['/Users/example/report.pdf'],
          position: { x: 240, y: 120 },
        },
      });

      expect(invoke).toHaveBeenCalledWith('native_drag_locations', {
        paths: ['/Users/example/report.pdf'],
      });
      expect(listener).toHaveBeenCalledWith({
        locations: [{ providerId: 'local', uri: 'file:///Users/example/report.pdf' }],
        position: { x: 240, y: 120 },
      });
    });
  });

  describe('native drag movement', () => {
    async function subscribed() {
      let handler: ((event: { payload: object }) => Promise<void>) | undefined;
      onDragDropEvent.mockImplementation((candidate) => {
        handler = candidate;
        return Promise.resolve(vi.fn());
      });
      const events = vi.fn();
      await new TauriFileManagerClient().subscribeNativeFileDrops(vi.fn(), events);
      return { events, send: async (payload: object) => handler?.({ payload }) };
    }

    it('forwards where an incoming drag is', async () => {
      const { events, send } = await subscribed();

      await send({ type: 'enter', paths: ['/a'], position: { x: 1, y: 2 } });
      await send({ type: 'over', position: { x: 3, y: 4 } });
      await send({ type: 'leave' });

      expect(events.mock.calls.map(([event]) => event)).toEqual([
        { type: 'over', position: { x: 1, y: 2 } },
        { type: 'over', position: { x: 3, y: 4 } },
        { type: 'leave' },
      ]);
    });

    it('says when dropped paths cannot be resolved', async () => {
      const { events, send } = await subscribed();
      invoke.mockRejectedValue(new Error('no'));
      const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);

      await send({ type: 'drop', paths: ['/a'], position: { x: 1, y: 2 } });

      expect(events.mock.calls.map(([event]) => event)).toEqual([
        { type: 'drop' },
        { type: 'settled' },
      ]);
      error.mockRestore();
    });
  });

  describe('getFileIcon', () => {
    it('converts the Tauri byte array and silently falls back on errors', async () => {
      invoke.mockResolvedValueOnce([0x89, 0x50, 0x4e, 0x47]);
      const client = new TauriFileManagerClient();

      await expect(client.getFileIcon('file:///report.pdf')).resolves.toEqual(
        new Uint8Array([0x89, 0x50, 0x4e, 0x47]),
      );
      expect(invoke).toHaveBeenCalledWith('get_file_icon', { uri: 'file:///report.pdf' });

      invoke.mockRejectedValueOnce(new Error('unsupported'));
      await expect(client.getFileIcon('file:///report.pdf')).resolves.toBeUndefined();
    });
  });

  describe('getRuntimeCapabilities', () => {
    it('invokes the get_runtime_capabilities command and returns its result', async () => {
      const fixture = fixtureCapabilities();
      invoke.mockResolvedValue(fixture);
      const client = new TauriFileManagerClient();

      const result = await client.getRuntimeCapabilities();

      expect(result).toEqual(fixture);
      expect(invoke).toHaveBeenCalledWith('get_runtime_capabilities');
    });

    it('propagates a command rejection without wrapping it', async () => {
      const commandError = new Error('boom');
      invoke.mockRejectedValue(commandError);
      const client = new TauriFileManagerClient();

      await expect(client.getRuntimeCapabilities()).rejects.toBe(commandError);
    });
  });

  describe('semantic component transport', () => {
    it('invokes all read commands using their exact registered names', async () => {
      const client = new TauriFileManagerClient();
      invoke
        .mockResolvedValueOnce({
          authority: 'deterministicMock',
          runtimeExecutableDownload: 'simulated',
          operations: ['viewStatus'],
        })
        .mockResolvedValueOnce({
          lifecycle: { state: 'absent' },
          components: [],
          diskUse: { categories: [], totalBytes: 0 },
        })
        .mockResolvedValueOnce([]);

      await client.getSemanticComponentCapabilities();
      await client.getSemanticComponentStatus();
      await client.listSemanticComponentProfiles();

      expect(invoke).toHaveBeenNthCalledWith(1, 'get_semantic_component_capabilities');
      expect(invoke).toHaveBeenNthCalledWith(2, 'get_semantic_component_status');
      expect(invoke).toHaveBeenNthCalledWith(3, 'list_semantic_component_profiles');
    });

    it('invokes every lifecycle command with the request wrapper expected by Rust', async () => {
      invoke.mockResolvedValue(undefined);
      const client = new TauriFileManagerClient();
      const offerRequest = { profile: 'compactMultilingual' as const };
      const acceptRequest = { offerId: 'offer-1' };
      const removalPlanRequest = { enrolmentId: 'library-1' };
      const removalConfirmation = { planId: 'removal-plan-1' };
      const moveRequest = { destination: '/semantic-data' };
      const uninstallRequest = { indexDecision: 'delete' as const };
      const patchRequest = { componentId: 'worker' };
      const estimate = { documents: 12, sourceBytes: 34 };
      const importRequest = {
        sourcePath: '/models/local',
        modelId: 'local-model',
        upstreamRevision: 'revision-1',
        licenseSpdx: 'Apache-2.0',
        licenseNotice: 'Local fixture',
        tokenizer: 'tokenizer',
        dimensions: 384,
        normalization: 'unitLength' as const,
        runtimeComponentId: 'runtime',
        runtimeVersionRequirement: '^1',
        languageCoverage: ['en'],
        estimatedDiskBytes: 100,
        estimatedRamBytes: 200,
        profile: 'compactEnglish' as const,
        estimate,
      };
      const planRequest = { profile: 'multilingualQuality' as const, estimate };
      const confirmRequest = { migrationId: 'migration-1' };
      const checkpointRequest = {
        migrationId: 'migration-1',
        completedDocuments: 12,
        resumeCursor: 'cursor-12',
      };
      const completeRequest = { migrationId: 'migration-1' };

      await client.createSemanticComponentInstallationOffer(offerRequest);
      await client.acceptSemanticComponentInstallationOffer(acceptRequest);
      await client.pauseSemanticComponentIndexing();
      await client.resumeSemanticComponentIndexing();
      await client.createSemanticComponentIndexRemovalPlan(removalPlanRequest);
      await client.confirmSemanticComponentIndexRemoval(removalConfirmation);
      await client.moveSemanticComponentData(moveRequest);
      await client.uninstallSemanticComponents(uninstallRequest);
      await client.installSemanticComponentWorkerPatch(patchRequest);
      await client.importSemanticComponentLocalModel(importRequest);
      await client.planSemanticComponentModelMigration(planRequest);
      await client.confirmSemanticComponentModelMigration(confirmRequest);
      await client.checkpointSemanticComponentModelMigration(checkpointRequest);
      await client.completeSemanticComponentModelMigration(completeRequest);

      expect(invoke.mock.calls).toEqual([
        ['create_semantic_component_installation_offer', { request: offerRequest }],
        ['accept_semantic_component_installation_offer', { request: acceptRequest }],
        ['pause_semantic_component_indexing'],
        ['resume_semantic_component_indexing'],
        ['create_semantic_component_index_removal_plan', { request: removalPlanRequest }],
        ['confirm_semantic_component_index_removal', { request: removalConfirmation }],
        ['move_semantic_component_data', { request: moveRequest }],
        ['uninstall_semantic_components', { request: uninstallRequest }],
        ['install_semantic_component_worker_patch', { request: patchRequest }],
        ['import_semantic_component_local_model', { request: importRequest }],
        ['plan_semantic_component_model_migration', { request: planRequest }],
        ['confirm_semantic_component_model_migration', { request: confirmRequest }],
        ['checkpoint_semantic_component_model_migration', { request: checkpointRequest }],
        ['complete_semantic_component_model_migration', { request: completeRequest }],
      ]);
    });
  });

  describe('semantic library transport', () => {
    it('uses the exact registered command names and request wrappers', async () => {
      invoke.mockResolvedValue({});
      const client = new TauriFileManagerClient();
      const location = { providerId: 'local', uri: 'file:///docs' };
      const context = { workspaceId: 'workspace-1', location };
      const previewRequest = { ...context, recursive: true };
      const confirmation = {
        confirmationId: 'confirmation-1',
        policyRevision: 1,
        ...context,
      };
      const planRequest = { policyRevision: 1, ...context };
      const cleanupRequest = { planId: 'plan-1', policyRevision: 1 };
      const revisionRequest = { policyRevision: 1 };
      const mediaRequest = {
        policyRevision: 1,
        images: true,
        audio: true,
        video: false,
        confirmRemoval: false,
      };
      const overridesRequest = {
        rootId: 'root-1',
        workspaceId: context.workspaceId,
        policyRevision: 1,
        overrides: [{ reason: 'hidden' as const, action: 'include' as const }],
      };

      await client.getSemanticLibraryCapabilities();
      await client.getSemanticLibraryStatus();
      await client.updateGemmaMedia(mediaRequest);
      await client.getSemanticFolderStatus(context);
      await client.previewSemanticEnrolment(previewRequest);
      await client.confirmSemanticEnrolment(confirmation);
      await client.planSemanticExclusion(planRequest);
      await client.confirmSemanticExclusion(confirmation);
      await client.resumeSemanticCleanup(cleanupRequest);
      await client.pauseSemanticLibrary(revisionRequest);
      await client.resumeSemanticLibrary(revisionRequest);
      await client.updateSemanticEligibilityOverrides(overridesRequest);

      expect(invoke.mock.calls).toEqual([
        ['get_semantic_library_capabilities'],
        ['get_semantic_library_status'],
        ['update_gemma_media', { request: mediaRequest }],
        ['get_semantic_folder_status', { request: context }],
        ['preview_semantic_enrolment', { request: previewRequest }],
        ['confirm_semantic_enrolment', { request: confirmation }],
        ['plan_semantic_exclusion', { request: planRequest }],
        ['confirm_semantic_exclusion', { request: confirmation }],
        ['resume_semantic_cleanup', { request: cleanupRequest }],
        ['pause_semantic_library', { request: revisionRequest }],
        ['resume_semantic_library', { request: revisionRequest }],
        ['update_semantic_eligibility_overrides', { request: overridesRequest }],
      ]);
    });
  });

  describe('cancelDiskUsage', () => {
    it('invokes the matching cancellation command', async () => {
      invoke.mockResolvedValue(undefined);
      const client = new TauriFileManagerClient();

      await client.cancelDiskUsage('scan-1');

      expect(invoke).toHaveBeenCalledWith('cancel_disk_usage', { scanId: 'scan-1' });
    });
  });

  describe('getSystemLocations', () => {
    it('invokes the matching Tauri command', async () => {
      const locations = [
        {
          name: 'Example Drive',
          kind: 'cloud',
          location: { providerId: 'local', uri: 'file:///Example' },
        },
      ] as const;
      invoke.mockResolvedValue(locations);

      await expect(new TauriFileManagerClient().getSystemLocations()).resolves.toEqual(locations);
      expect(invoke).toHaveBeenCalledWith('get_system_locations');
    });
  });

  describe('getVolumes', () => {
    it('invokes the matching Tauri command', async () => {
      const volumes = [
        { name: 'Macintosh HD', location: { providerId: 'local', uri: 'file:///' } },
      ] as const;
      invoke.mockResolvedValue(volumes);

      await expect(new TauriFileManagerClient().getVolumes()).resolves.toEqual(volumes);
      expect(invoke).toHaveBeenCalledWith('get_volumes');
    });
  });

  describe('directory methods', () => {
    it('invokes navigate_pane with the request wrapper expected by Tauri', async () => {
      const snapshot = {
        paneId: 'left',
        requestId: 'request-1',
        revision: 1,
        location: { providerId: 'local', uri: 'file:///' },
        entries: [],
        hasMore: false,
        loadingState: { type: 'loaded' },
      };
      invoke.mockResolvedValue(snapshot);
      const client = new TauriFileManagerClient();
      const request = {
        workspaceId: 'workspace-1',
        paneId: 'left',
        requestId: 'request-1',
        location: { providerId: 'local', uri: 'file:///' },
      };

      await expect(client.navigatePane(request)).resolves.toEqual(snapshot);
      expect(invoke).toHaveBeenCalledWith('navigate_pane', { request });
    });
  });

  describe('discoverApplicationUninstallCandidates', () => {
    it('invokes discover_application_uninstall_candidates with the request wrapper expected by Tauri', async () => {
      const result = {
        bundleIdentifier: 'com.example.Widget',
        productName: 'Widget',
        relatedFiles: [
          {
            location: { providerId: 'local', uri: 'file:///Users/erik/Library/Caches/Widget' },
            sizeBytes: 1024,
            removable: true,
          },
        ],
      };
      invoke.mockResolvedValue(result);
      const client = new TauriFileManagerClient();
      const request = { location: { providerId: 'local', uri: 'file:///Applications/Widget.app' } };

      await expect(client.discoverApplicationUninstallCandidates(request)).resolves.toEqual(result);
      expect(invoke).toHaveBeenCalledWith('discover_application_uninstall_candidates', {
        request,
      });
    });
  });

  describe('removeApplicationDockIcon', () => {
    it('invokes remove_application_dock_icon with the request wrapper expected by Tauri', async () => {
      invoke.mockResolvedValue({ removed: true });
      const client = new TauriFileManagerClient();
      const request = { location: { providerId: 'local', uri: 'file:///Applications/Widget.app' } };

      await expect(client.removeApplicationDockIcon(request)).resolves.toEqual({ removed: true });
      expect(invoke).toHaveBeenCalledWith('remove_application_dock_icon', { request });
    });
  });

  describe('operation methods', () => {
    it('invokes semantic operation commands without enumerating source files', async () => {
      const request = {
        type: 'copy',
        sources: [{ providerId: 'local', uri: 'file:///Documents' }],
        destination: { providerId: 'local', uri: 'file:///Archive' },
        conflictPolicy: 'ask',
      } as const;
      const dto = {
        id: 'operation-1',
        type: 'copy',
        state: 'queued',
        sources: request.sources,
        destination: request.destination,
        progress: { completedItems: 0, completedBytes: 0 },
        conflictPolicy: 'ask',
        createdAt: '2026-07-31T12:00:00Z',
        errors: [],
        undo: { available: false, reason: 'Operation has not completed.', operationId: null },
      };
      const operation = {
        id: dto.id,
        kind: dto.type,
        state: dto.state,
        sources: dto.sources,
        destination: dto.destination,
        progress: dto.progress,
        conflictPolicy: dto.conflictPolicy,
        createdAt: dto.createdAt,
        undo: { available: false, reason: 'Operation has not completed.' },
      };
      invoke.mockResolvedValue(dto);
      const client = new TauriFileManagerClient();

      await expect(client.startOperation(request)).resolves.toEqual(operation);
      expect(invoke).toHaveBeenCalledWith('start_operation', { request });
      await client.pauseOperation(operation.id);
      expect(invoke).toHaveBeenCalledWith('pause_operation', { operationId: operation.id });
      await client.resumeOperation(operation.id);
      expect(invoke).toHaveBeenCalledWith('resume_operation', { operationId: operation.id });
      await client.cancelOperation(operation.id);
      expect(invoke).toHaveBeenCalledWith('cancel_operation', { operationId: operation.id });
      await expect(client.undoOperation(operation.id)).resolves.toEqual(operation);
      expect(invoke).toHaveBeenCalledWith('undo_operation', { operationId: operation.id });
    });
  });

  describe('search methods', () => {
    it('invokes start_search and returns the searchId/location', async () => {
      const request = {
        query: 'report',
        roots: [{ providerId: 'local', uri: 'file:///Documents' }],
        workspaceId: 'workspace-1',
      };
      const result = {
        searchId: 'search-1',
        location: { providerId: 'local', uri: 'search://local/search-1' },
        limitations: [],
        executionMode: 'mixed',
      };
      invoke.mockResolvedValue(result);
      const client = new TauriFileManagerClient();

      await expect(client.startSearch(request)).resolves.toEqual(result);
      expect(invoke).toHaveBeenCalledWith('start_search', { request });
    });

    it('invokes cancel_search with the searchId', async () => {
      invoke.mockResolvedValue(undefined);
      const client = new TauriFileManagerClient();

      await client.cancelSearch('search-1');

      expect(invoke).toHaveBeenCalledWith('cancel_search', { searchId: 'search-1' });
    });
  });

  describe('comparison methods', () => {
    it('invokes start_comparison and returns the comparisonId', async () => {
      const request = {
        workspaceId: 'workspace-1',
        left: { providerId: 'local', uri: 'file:///left' },
        right: { providerId: 'local', uri: 'file:///right' },
        criteria: 'sizeAndTimestamp' as const,
      };
      const result = { comparisonId: 'comparison-1' };
      invoke.mockResolvedValue(result);
      const client = new TauriFileManagerClient();

      await expect(client.startComparison(request)).resolves.toEqual(result);
      expect(invoke).toHaveBeenCalledWith('start_comparison', { request });
    });

    it('invokes get_comparison with paging and filter options', async () => {
      const page = {
        comparisonId: 'comparison-1',
        left: { providerId: 'local', uri: 'file:///left' },
        right: { providerId: 'local', uri: 'file:///right' },
        criteria: 'nameOnly' as const,
        offset: 5,
        limit: 50,
        total: 1,
        entries: [],
        isComplete: true,
        warningsCount: 0,
      };
      invoke.mockResolvedValue(page);
      const client = new TauriFileManagerClient();

      await expect(
        client.getComparison('comparison-1', { offset: 5, limit: 50, differencesOnly: true }),
      ).resolves.toEqual(page);
      expect(invoke).toHaveBeenCalledWith('get_comparison', {
        comparisonId: 'comparison-1',
        offset: 5,
        limit: 50,
        differencesOnly: true,
      });
    });

    it('invokes cancel_comparison with the comparisonId', async () => {
      invoke.mockResolvedValue(undefined);
      const client = new TauriFileManagerClient();

      await client.cancelComparison('comparison-1');

      expect(invoke).toHaveBeenCalledWith('cancel_comparison', { comparisonId: 'comparison-1' });
    });

    it('invokes generate_sync_plan with the mode', async () => {
      const plan = { comparisonId: 'comparison-1', items: [] };
      invoke.mockResolvedValue(plan);
      const client = new TauriFileManagerClient();

      await expect(
        client.generateSyncPlan('comparison-1', { mode: 'twoWayUpdate' }),
      ).resolves.toEqual(plan);
      expect(invoke).toHaveBeenCalledWith('generate_sync_plan', {
        comparisonId: 'comparison-1',
        request: { mode: 'twoWayUpdate', include: [], exclude: [] },
      });
    });

    it('sends profile filters when generating and the conflict policy when applying', async () => {
      invoke.mockResolvedValue({ comparisonId: 'comparison-1', items: [], operationIds: [] });
      const client = new TauriFileManagerClient();

      await client.generateSyncPlan('comparison-1', {
        mode: 'mirrorLeftToRight',
        include: ['*.jpg'],
        exclude: ['cache'],
      });
      await client.applySyncPlan('comparison-1', { items: [], conflictPolicy: 'renameNew' });

      expect(invoke).toHaveBeenCalledWith('generate_sync_plan', {
        comparisonId: 'comparison-1',
        request: { mode: 'mirrorLeftToRight', include: ['*.jpg'], exclude: ['cache'] },
      });
      expect(invoke).toHaveBeenCalledWith('apply_sync_plan', {
        comparisonId: 'comparison-1',
        request: { items: [], conflictPolicy: 'renameNew' },
      });
    });

    it('invokes apply_sync_plan, omitting undefined sides from the wire request', async () => {
      const result = { operationIds: ['operation-1'] };
      invoke.mockResolvedValue(result);
      const client = new TauriFileManagerClient();

      await expect(
        client.applySyncPlan('comparison-1', {
          items: [{ relativePath: 'a.txt', status: 'onlyLeft', action: 'copyLeftToRight' }],
        }),
      ).resolves.toEqual(result);
      expect(invoke).toHaveBeenCalledWith('apply_sync_plan', {
        comparisonId: 'comparison-1',
        request: {
          items: [{ relativePath: 'a.txt', status: 'onlyLeft', action: 'copyLeftToRight' }],
        },
      });
    });
  });

  describe('file range and content search methods', () => {
    it('invokes read_file_range and returns the chunk', async () => {
      const request = {
        location: { providerId: 'local', uri: 'file:///report.txt' },
        offset: 0,
        length: 3,
      };
      const chunk = { data: [1, 2, 3], offset: 0, length: 3, eof: false, probablyBinary: false };
      invoke.mockResolvedValue(chunk);
      const client = new TauriFileManagerClient();

      await expect(client.readFileRange(request)).resolves.toEqual(chunk);
      expect(invoke).toHaveBeenCalledWith('read_file_range', { request });
    });

    it('uses the shared DOCX session DTOs for open, resource read, and close', async () => {
      const client = new TauriFileManagerClient();
      const location = { providerId: 'local', uri: 'file:///report.docx' };
      const preview = {
        sessionId: 'docx-session',
        sourceRevision: 'r1',
        sourceBytes: 1024,
        html: '<p>Report</p>',
        resources: [],
        omittedFeatures: ['exact pagination'],
      };
      invoke
        .mockResolvedValueOnce(preview)
        .mockResolvedValueOnce({ data: [137, 80], mediaType: 'image/png' })
        .mockResolvedValueOnce(undefined);

      await expect(client.openDocxPreview({ location })).resolves.toEqual(preview);
      await expect(
        client.readDocxPreviewResource({
          sessionId: 'docx-session',
          resourceId: 'image-1',
        }),
      ).resolves.toEqual({ data: [137, 80], mediaType: 'image/png' });
      await expect(client.closeDocxPreview({ sessionId: 'docx-session' })).resolves.toBeUndefined();
      expect(invoke).toHaveBeenNthCalledWith(1, 'open_docx_preview', {
        request: { location },
      });

      expect(invoke).toHaveBeenNthCalledWith(2, 'read_docx_preview_resource', {
        request: { sessionId: 'docx-session', resourceId: 'image-1' },
      });

      expect(invoke).toHaveBeenNthCalledWith(3, 'close_docx_preview', {
        request: { sessionId: 'docx-session' },
      });
    });

    it('uses the shared PPTX session DTOs for open, PDF range read, and close', async () => {
      const client = new TauriFileManagerClient();
      const location = { providerId: 'local', uri: 'file:///briefing.pptx' };
      const preview = {
        sessionId: 'pptx-session',
        sourceRevision: 'r1',
        sourceBytes: 2048,
        slideCount: 3,
        firstPagePdf: [37, 80, 68, 70],
      };
      invoke
        .mockResolvedValueOnce(preview)
        .mockResolvedValueOnce({ data: [37, 80, 68, 70], offset: 0, length: 4, eof: false })
        .mockResolvedValueOnce(undefined);

      await expect(client.openPptxPreview({ location })).resolves.toEqual(preview);
      await expect(
        client.readPptxPreviewPdf({
          sessionId: 'pptx-session',
          offset: 0,
          length: 4,
        }),
      ).resolves.toEqual({ data: [37, 80, 68, 70], offset: 0, length: 4, eof: false });
      await expect(client.closePptxPreview({ sessionId: 'pptx-session' })).resolves.toBeUndefined();
      expect(invoke).toHaveBeenNthCalledWith(1, 'open_pptx_preview', {
        request: { location },
      });
      expect(invoke).toHaveBeenNthCalledWith(2, 'read_pptx_preview_pdf', {
        request: { sessionId: 'pptx-session', offset: 0, length: 4 },
      });
      expect(invoke).toHaveBeenNthCalledWith(3, 'close_pptx_preview', {
        request: { sessionId: 'pptx-session' },
      });
    });

    it('invokes search_in_file and returns the matches', async () => {
      const request = {
        location: { providerId: 'local', uri: 'file:///report.txt' },
        query: 'error',
        regex: false,
        caseSensitive: false,
        wholeWord: false,
      };
      const result = { matches: [{ lineNumber: 1, offset: 0, length: 5 }], truncated: false };
      invoke.mockResolvedValue(result);
      const client = new TauriFileManagerClient();

      await expect(client.searchInFile(request)).resolves.toEqual(result);
      expect(invoke).toHaveBeenCalledWith('search_in_file', { request });
    });

    it('uses the same structured-view DTOs for open, rows, JSON, status, update, search, and close', async () => {
      const client = new TauriFileManagerClient();
      const location = { providerId: 'local', uri: 'file:///report.csv' };
      const openRequest = { location, format: 'csv' as const, headerMode: 'auto' as const };
      const view = {
        sessionId: 'session-1',
        kind: 'table',
        sourceRevision: 'r1',
        sourceBytes: 10,
        randomAccess: true,
        delimiter: ',',
        headerMode: 'auto',
        headers: ['name'],
        rows: [],
        indexedBytes: 10,
        indexedRows: 0,
        totalRows: 0,
        indexingComplete: true,
      };
      invoke.mockResolvedValueOnce(view);
      await expect(client.openStructuredView(openRequest)).resolves.toEqual(view);
      expect(invoke).toHaveBeenLastCalledWith('open_structured_view', { request: openRequest });

      invoke.mockResolvedValueOnce({
        indexedBytes: 10,
        indexedRows: 0,
        totalRows: 0,
        indexingComplete: true,
      });
      await client.getStructuredViewStatus({ sessionId: 'session-1' });
      expect(invoke).toHaveBeenLastCalledWith('structured_view_status', {
        request: { sessionId: 'session-1' },
      });

      invoke.mockResolvedValueOnce(view);
      await client.updateStructuredView({
        sessionId: 'session-1',
        selectedSheet: 'Details',
      });
      expect(invoke).toHaveBeenLastCalledWith('update_structured_view', {
        request: { sessionId: 'session-1', selectedSheet: 'Details' },
      });

      invoke.mockResolvedValueOnce({
        rows: [],
        indexedRows: 0,
        totalRows: 0,
        indexingComplete: true,
      });
      await client.readStructuredRows({ sessionId: 'session-1', startRow: 0, count: 100 });
      expect(invoke).toHaveBeenLastCalledWith('read_structured_rows', {
        request: { sessionId: 'session-1', startRow: 0, count: 100 },
      });

      invoke.mockResolvedValueOnce({ data: [], offset: 0, eof: true, tokens: [] });
      await client.readStructuredJsonWindow({ sessionId: 'session-1', offset: 0, length: 65_536 });
      expect(invoke).toHaveBeenLastCalledWith('read_structured_json_window', {
        request: { sessionId: 'session-1', offset: 0, length: 65_536 },
      });

      invoke.mockResolvedValueOnce({ matches: [], nextCursor: null, indexingComplete: true });
      await client.searchStructuredRows({
        sessionId: 'session-1',
        query: 'Ada',
        cursor: 0,
        limit: 20,
      });
      expect(invoke).toHaveBeenLastCalledWith('search_structured_rows', {
        request: { sessionId: 'session-1', query: 'Ada', cursor: 0, limit: 20 },
      });

      invoke.mockResolvedValueOnce(undefined);
      await client.closeStructuredView({ sessionId: 'session-1' });
      expect(invoke).toHaveBeenLastCalledWith('close_structured_view', {
        request: { sessionId: 'session-1' },
      });
    });
  });

  describe('workspace methods', () => {
    it('invokes get_workspace and normalizes the result', async () => {
      invoke.mockResolvedValue({
        id: 'workspace-1',
        name: 'Workspace',
        revision: 1,
        layout: { type: 'pane', paneId: 'pane-1' },
        panes: [],
        activePaneId: 'pane-1',
        operationCentre: { visible: false, height: 180 },
      });
      const client = new TauriFileManagerClient();

      await expect(client.getWorkspace('workspace-1')).resolves.toEqual(
        expect.objectContaining({ id: 'workspace-1', panesById: {} }),
      );
      expect(invoke).toHaveBeenCalledWith('get_workspace', { workspaceId: 'workspace-1' });
    });
  });

  describe('subscribe', () => {
    it('connects the Tauri event stream and forwards dispatched events to the listener', async () => {
      invoke.mockResolvedValue('subscription-1');
      const client = new TauriFileManagerClient();
      const listener = vi.fn();

      const unsubscribe = await client.subscribe(listener);

      expect(typeof unsubscribe).toBe('function');
      expect(invoke).toHaveBeenCalledWith('subscribe_events', {
        onEvent: expect.any(MockChannel),
      });
    });
  });
});

describe('AbortSignal handling', () => {
  it('rejects before sending the command when the signal is already aborted', async () => {
    const controller = new AbortController();
    controller.abort();

    await expect(new TauriFileManagerClient().getSettings(controller.signal)).rejects.toMatchObject(
      {
        name: 'AbortError',
      },
    );

    expect(invoke).not.toHaveBeenCalled();
  });

  it('stops waiting with an AbortError when the signal aborts while the command runs', async () => {
    invoke.mockReturnValue(new Promise(() => undefined));
    const controller = new AbortController();

    const pending = new TauriFileManagerClient().getSettings(controller.signal);
    controller.abort();

    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
  });

  it('still resolves normally when the signal never aborts', async () => {
    invoke.mockResolvedValue(null);

    await expect(
      new TauriFileManagerClient().getToolbarLayout(new AbortController().signal),
    ).resolves.toBeUndefined();
  });
});
