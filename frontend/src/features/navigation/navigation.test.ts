import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../api/fetch-mutator';
import type {
  DirectorySnapshot,
  EntryId,
  Location,
  PaneId,
  WorkspaceProjection,
} from '../../models';
import { setUnlockedVaults } from '../encrypted-folders/vault-names';
import {
  createNavigationController,
  lastPathSegment,
  listingOptionsChanged,
  type NavigationClient,
  type PaneDirectoryView,
  parentLocation,
} from './navigation';

function workspace(
  uri = 'file:///home/erik',
  providerId = 'local',
  viewOverrides: Partial<{
    sort: { columnId: string; direction: 'ascending' | 'descending' }[];
    showHidden: boolean;
    foldersFirst: boolean;
  }> = {},
): WorkspaceProjection {
  return {
    id: 'workspace',
    name: 'Workspace',
    revision: 1,
    layout: { type: 'pane', paneId: 'left' },
    paneOrder: ['left'],
    panesById: {
      left: {
        id: 'left',
        tabOrder: ['tab'],
        activeTabId: 'tab',
        tabsById: {
          tab: {
            id: 'tab',
            title: 'erik',
            location: { providerId, uri },
            canNavigateBack: true,
            canNavigateForward: true,
            view: {
              sort: [],
              columns: [],
              showHidden: false,
              foldersFirst: true,
              quickFilter: null,
              ...viewOverrides,
            },
          },
        },
      },
    },
    activePaneId: 'left',
    operationCentre: { visible: false, height: 240 },
    ephemeral: false,
  };
}

/** Two independent tabs in one pane, `active` selecting which one is currently shown. */
function workspaceWithTwoTabs(active: 'tab-a' | 'tab-b' = 'tab-a'): WorkspaceProjection {
  const emptyView = {
    sort: [],
    columns: [],
    showHidden: false,
    foldersFirst: true,
    quickFilter: null,
  };
  return {
    id: 'workspace',
    name: 'Workspace',
    revision: 1,
    layout: { type: 'pane', paneId: 'left' },
    paneOrder: ['left'],
    panesById: {
      left: {
        id: 'left',
        tabOrder: ['tab-a', 'tab-b'],
        activeTabId: active,
        tabsById: {
          'tab-a': {
            id: 'tab-a',
            title: 'a',
            location: { providerId: 'local', uri: 'file:///a' },
            canNavigateBack: false,
            canNavigateForward: false,
            view: emptyView,
          },
          'tab-b': {
            id: 'tab-b',
            title: 'b',
            location: { providerId: 'local', uri: 'file:///b' },
            canNavigateBack: false,
            canNavigateForward: false,
            view: emptyView,
          },
        },
      },
    },
    activePaneId: 'left',
    operationCentre: { visible: false, height: 240 },
    ephemeral: false,
  };
}

function snapshot(
  requestId: string,
  uri: string,
  names: readonly string[],
  overrides: Partial<DirectorySnapshot> = {},
): DirectorySnapshot {
  return {
    paneId: 'left',
    requestId,
    revision: 1,
    location: { providerId: 'local', uri },
    entries: names.map((name) => ({
      id: `${uri}/${name}` as EntryId,
      location: { providerId: 'local', uri: `${uri}/${name}` },
      name,
      kind: 'directory' as const,
      hidden: false,
      readOnly: false,
      metadataRevision: 1,
    })),
    hasMore: false,
    loadingState: { type: 'loaded' },
    ...overrides,
    writable: overrides.writable ?? true,
  };
}

function deferred<T>(): {
  readonly promise: Promise<T>;
  readonly resolve: (value: T) => void;
  readonly reject: (reason: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function setup(initial = workspace()): {
  readonly client: NavigationClient;
  readonly getWorkspace: () => WorkspaceProjection;
  readonly views: PaneDirectoryView[];
  readonly replaceWorkspace: (next: WorkspaceProjection) => void;
} {
  let current = initial;
  const replaceWorkspace = vi.fn((next: WorkspaceProjection) => {
    current = next;
  });
  return {
    client: {
      listDirectory: vi.fn(),
      navigatePane: vi.fn(),
      dispatchWorkspaceCommand: vi.fn(),
      getWorkspace: vi.fn(),
    },
    getWorkspace: () => current,
    views: [],
    replaceWorkspace: (next) => replaceWorkspace(next),
  };
}

function echoingSnapshot(
  client: NavigationClient,
  uri: string,
  names: readonly string[],
  overrides: Partial<DirectorySnapshot> = {},
): void {
  vi.mocked(client.listDirectory).mockImplementation(async (request) =>
    snapshot(request.requestId, uri, names, overrides),
  );
}

describe('parentLocation', () => {
  it('finds parents and keeps filesystem roots stable', () => {
    expect(parentLocation({ providerId: 'local', uri: 'file:///home/erik' }).uri).toBe(
      'file:///home',
    );
    expect(parentLocation({ providerId: 'local', uri: 'file:///' }).uri).toBe('file:///');
    expect(parentLocation({ providerId: 'file', uri: 'mock:///Documents' }).uri).toBe('mock:///');
  });

  it('leaves an archive root for the containing filesystem directory', () => {
    expect(
      parentLocation({ providerId: 'archive', uri: 'archive:///home/erik/comic.zip!/' }),
    ).toEqual({ providerId: 'local', uri: 'file:///home/erik' });
  });

  it('steps out of a nested archive to the folder holding it', () => {
    expect(
      parentLocation({ providerId: 'archive', uri: 'archive:///tmp/a.zip!/docs/b.zip!/' }),
    ).toEqual({ providerId: 'archive', uri: 'archive:///tmp/a.zip!/docs' });
    expect(
      parentLocation({ providerId: 'archive', uri: 'archive:///tmp/a.zip!/docs/b.zip!/x/y' }),
    ).toEqual({ providerId: 'archive', uri: 'archive:///tmp/a.zip!/docs/b.zip!/x' });
    expect(
      lastPathSegment({ providerId: 'archive', uri: 'archive:///tmp/a.zip!/docs/b.zip!/' }),
    ).toBe('b.zip');
  });

  it('names the archive file the parent listing should put the cursor on', () => {
    expect(
      lastPathSegment({ providerId: 'archive', uri: 'archive:///home/erik/comic.zip!/' }),
    ).toBe('comic.zip');
    expect(
      lastPathSegment({ providerId: 'archive', uri: 'archive:///home/erik/my%20comic.cbz!/' }),
    ).toBe('my comic.cbz');
  });

  it('moves between directories inside an archive before leaving its root', () => {
    expect(
      parentLocation({
        providerId: 'archive',
        uri: 'archive:///home/erik/comic.zip!/chapter/pages',
      }),
    ).toEqual({ providerId: 'archive', uri: 'archive:///home/erik/comic.zip!/chapter' });
  });
});

describe('navigation controller', () => {
  it('shows loading synchronously and lists the real current directory', async () => {
    const context = setup();
    echoingSnapshot(context.client, 'file:///home/erik', ['Documents']);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    const loading = controller.load('left');

    expect(context.views.at(-1)?.state).toEqual({ type: 'loading' });
    await loading;
    expect(context.views.at(-1)?.entries[0]?.name).toBe('Documents');
    expect(context.client.listDirectory).toHaveBeenCalledOnce();
  });

  it('uses the hub visibility setting independently of the current pane preference', async () => {
    const uri = 'search://local/documents';
    const context = setup(workspace(uri, 'search', { showHidden: false }));
    echoingSnapshot(context.client, uri, ['.notes.md']);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
      getHiddenVisibility: (location) => (location.uri === uri ? true : undefined),
    });

    await controller.load('left');

    expect(context.client.listDirectory).toHaveBeenCalledWith(
      expect.objectContaining({ showHidden: true }),
      expect.any(AbortSignal),
    );
  });

  it('includes document types that only appear on later pages of a completed hub scan', async () => {
    const uri = 'search://local/documents';
    const context = setup(workspace(uri, 'search'));
    vi.mocked(context.client.listDirectory)
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, uri, ['notes.md'], {
          hasMore: true,
          continuationToken: 'next',
        }),
      )
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, uri, ['report.pdf', 'slides.pptx', 'book.epub']),
      );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.load('left', { background: true, allPages: true });

    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual([
      'notes.md',
      'report.pdf',
      'slides.pptx',
      'book.epub',
    ]);
    expect(context.views.at(-1)?.hasMore).toBe(false);
  });

  it('requests an archive credential and retries the same listing', async () => {
    const archive = { providerId: 'archive', uri: 'archive:///tmp/secret.zip!/' } as const;
    const context = setup(workspace(archive.uri, archive.providerId));
    vi.mocked(context.client.listDirectory)
      .mockRejectedValueOnce(
        new ApiError(400, { code: 'credentialRequired', message: 'archive password required' }),
      )
      .mockImplementationOnce(async (request) => snapshot(request.requestId, archive.uri, []));
    const requestArchivePassword = vi.fn().mockResolvedValue(true);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
      requestArchivePassword,
    });

    await controller.load('left');

    expect(requestArchivePassword).toHaveBeenCalledWith(
      expect.objectContaining({ uri: archive.uri }),
      false,
    );
    expect(context.client.listDirectory).toHaveBeenCalledTimes(2);
    expect(context.views.at(-1)?.state).toEqual({ type: 'loaded' });
  });

  it('keeps the current directory visible while a different folder loads', async () => {
    const context = setup();
    const initial = deferred<DirectorySnapshot>();
    const next = deferred<DirectorySnapshot>();
    vi.mocked(context.client.listDirectory).mockReturnValueOnce(initial.promise);
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(
      workspace('file:///home/erik/Documents'),
    );
    vi.mocked(context.client.navigatePane).mockReturnValue(next.promise);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    const firstLoad = controller.load('left');
    const firstRequestId = vi.mocked(context.client.listDirectory).mock.calls[0]?.[0].requestId;
    initial.resolve(snapshot(firstRequestId ?? '', 'file:///home/erik', ['Documents']));
    await firstLoad;

    const navigation = controller.navigate('left', {
      providerId: 'local',
      uri: 'file:///home/erik/Documents',
    });

    expect(context.views.at(-1)).toEqual(
      expect.objectContaining({
        state: { type: 'loading' },
        entries: [expect.objectContaining({ name: 'Documents' })],
      }),
    );
    await vi.waitFor(() => expect(context.client.navigatePane).toHaveBeenCalledOnce());
    const nextRequestId = vi.mocked(context.client.navigatePane).mock.calls[0]?.[0].requestId;
    next.resolve(snapshot(nextRequestId ?? '', 'file:///home/erik/Documents', ['Projects']));
    await navigation;
  });

  it('does not let a background refresh abort or preempt an in-flight explicit navigation', async () => {
    // Regression test: a `directory.delta` filesystem-watch event for the pane's OLD location
    // arriving while `navigate()` (e.g. to a fresh search:// location) is still fetching its own
    // snapshot used to abort that in-flight request via `begin()`, silently discarding the
    // navigation's results with no error and no results ever appearing in the pane.
    const context = setup();
    const pendingNavigate = deferred<DirectorySnapshot>();
    vi.mocked(context.client.navigatePane).mockReturnValue(pendingNavigate.promise);
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(
      workspace('file:///home/erik/Documents'),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    const navigation = controller.navigate('left', {
      providerId: 'local',
      uri: 'file:///home/erik/Documents',
    });
    await vi.waitFor(() => expect(context.client.navigatePane).toHaveBeenCalledOnce());

    await controller.load('left', { background: true });
    expect(context.client.listDirectory).not.toHaveBeenCalled();
    expect(context.client.navigatePane).toHaveBeenCalledOnce();

    const requestId = vi.mocked(context.client.navigatePane).mock.calls[0]?.[0].requestId;
    pendingNavigate.resolve(snapshot(requestId ?? '', 'file:///home/erik/Documents', ['Projects']));
    await navigation;

    expect(context.views.at(-1)?.entries[0]?.name).toBe('Projects');
    // The dropped refresh is replayed once the navigation lands: the backend won't re-announce a
    // change it already folded into its state, so the navigation snapshot may be stale.
    await vi.waitFor(() => expect(context.client.listDirectory).toHaveBeenCalledOnce());
  });

  it('lets a background refresh proceed normally when no explicit navigation is in flight', async () => {
    const context = setup();
    echoingSnapshot(context.client, 'file:///home/erik', ['Documents']);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.load('left', { background: true });

    expect(context.client.listDirectory).toHaveBeenCalledOnce();
    expect(context.views.at(-1)?.entries[0]?.name).toBe('Documents');
  });

  it('lets a background refresh proceed after an explicit navigation has completed', async () => {
    const context = setup();
    const destination = workspace('file:///home/erik/Documents');
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(request.requestId, 'file:///home/erik/Documents', ['first.txt']),
    );
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(destination);
    vi.mocked(context.client.listDirectory).mockImplementation(async (request) =>
      snapshot(request.requestId, 'file:///home/erik/Documents', ['first.txt', 'second.txt']),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', {
      providerId: 'local',
      uri: 'file:///home/erik/Documents',
    });
    await controller.load('left', { background: true });

    expect(context.client.listDirectory).toHaveBeenCalledOnce();
    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual([
      'first.txt',
      'second.txt',
    ]);
  });

  it('retries a failing background refresh silently instead of surfacing an error immediately', async () => {
    vi.useFakeTimers();
    try {
      const context = setup();
      vi.mocked(context.client.listDirectory)
        .mockRejectedValueOnce(new Error('connection dropped'))
        .mockRejectedValueOnce(new Error('connection dropped'))
        .mockImplementationOnce(async (request) =>
          snapshot(request.requestId, 'file:///home/erik', ['Documents']),
        );
      const controller = createNavigationController({
        client: context.client,
        getWorkspace: context.getWorkspace,
        replaceWorkspace: context.replaceWorkspace,
        updatePane: (_paneId, _tabId, view) => context.views.push(view),
      });

      await controller.load('left', { background: true });
      expect(context.client.listDirectory).toHaveBeenCalledOnce();
      // No error published yet: the failed background refresh leaves the current view untouched.
      expect(context.views).toHaveLength(0);

      await vi.advanceTimersByTimeAsync(10_000);
      expect(context.client.listDirectory).toHaveBeenCalledTimes(3);
      expect(context.views.at(-1)?.state).toEqual({ type: 'loaded' });
      expect(context.views.at(-1)?.entries[0]?.name).toBe('Documents');
    } finally {
      vi.useRealTimers();
    }
  });

  it('surfaces the error once a background refresh fails repeatedly in a row', async () => {
    vi.useFakeTimers();
    try {
      const context = setup();
      vi.mocked(context.client.listDirectory).mockRejectedValue(new Error('connection dropped'));
      const controller = createNavigationController({
        client: context.client,
        getWorkspace: context.getWorkspace,
        replaceWorkspace: context.replaceWorkspace,
        updatePane: (_paneId, _tabId, view) => context.views.push(view),
      });

      await controller.load('left', { background: true });
      await vi.advanceTimersByTimeAsync(10_000);

      expect(vi.mocked(context.client.listDirectory).mock.calls.length).toBeGreaterThan(3);
      expect(context.views.at(-1)?.state).toEqual({
        type: 'error',
        message: 'connection dropped',
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it('uses UUID request identifiers accepted by the transport DTO', async () => {
    const context = setup();
    echoingSnapshot(context.client, 'file:///home/erik', []);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.load('left');

    const request = vi.mocked(context.client.listDirectory).mock.calls[0]?.[0];
    expect(request?.requestId).toMatch(
      /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/,
    );
  });

  it('opens the destination before committing it to backend history', async () => {
    const context = setup();
    const next = workspace('file:///home/erik/Documents');
    const nextLocation = { providerId: 'local', uri: 'file:///home/erik/Documents' } as const;
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(next);
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(request.requestId, nextLocation.uri, ['Projects']),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', {
      providerId: 'local',
      uri: 'file:///home/erik/Documents',
    });

    expect(context.client.dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'navigateTab', navigationMode: 'push' }),
      expect.any(AbortSignal),
    );
    expect(context.client.navigatePane).toHaveBeenCalledWith(
      expect.objectContaining({ location: nextLocation }),
      expect.any(AbortSignal),
    );
  });

  it('commits the containing directory returned for an explicit file path', async () => {
    const context = setup();
    const requestedLocation = {
      providerId: 'local',
      uri: 'file:///home/erik/Documents/report.svg',
    } as const;
    const containingLocation = {
      providerId: 'local',
      uri: 'file:///home/erik/Documents',
    } as const;
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(request.requestId, containingLocation.uri, ['report.svg']),
    );
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(
      workspace(containingLocation.uri),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', requestedLocation);

    expect(context.client.navigatePane).toHaveBeenCalledWith(
      expect.objectContaining({ location: requestedLocation }),
      expect.any(AbortSignal),
    );
    expect(context.client.dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'navigateTab',
        location: containingLocation,
      }),
      expect.any(AbortSignal),
    );
    expect(context.views.at(-1)?.location).toEqual(containingLocation);
  });

  it('carries the current tab view (showHidden/sort/foldersFirst) over when navigating to a new location', async () => {
    const context = setup(
      workspace('file:///home/erik', 'local', {
        showHidden: true,
        foldersFirst: false,
        sort: [{ columnId: 'core.size', direction: 'descending' }],
      }),
    );
    const next = workspace('file:///home/erik/Documents');
    const nextLocation = { providerId: 'local', uri: 'file:///home/erik/Documents' } as const;
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(next);
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(request.requestId, nextLocation.uri, ['Projects']),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', nextLocation);

    // A favourite, breadcrumb, or subfolder navigation must not silently reset the tab back to
    // backend default view settings (show_hidden: false, folders_first: true) - it should carry
    // over whatever view options the tab currently has.
    expect(context.client.navigatePane).toHaveBeenCalledWith(
      expect.objectContaining({
        location: nextLocation,
        showHidden: true,
        foldersFirst: false,
        sort: [{ columnId: 'core.size', direction: 'descending' }],
      }),
      expect.any(AbortSignal),
    );
  });

  it('does not poison the tab location when opening an archive fails', async () => {
    const context = setup();
    const original = context.getWorkspace();
    const archiveLocation = {
      providerId: 'archive',
      uri: 'archive://file%3A%2F%2F%2Fhome%2Ferik%2Fcomic.cbr!/',
    } as const;
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(
      workspace(archiveLocation.uri, archiveLocation.providerId),
    );
    vi.mocked(context.client.navigatePane).mockRejectedValue(
      new ApiError(400, {
        code: 'invalidRequest',
        message: 'RAR archive browsing is not supported',
      }),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', archiveLocation);

    expect(context.client.navigatePane).toHaveBeenCalledWith(
      expect.objectContaining({ location: expect.objectContaining({ uri: archiveLocation.uri }) }),
      expect.any(AbortSignal),
    );
    expect(context.client.dispatchWorkspaceCommand).not.toHaveBeenCalled();
    expect(context.getWorkspace()).toBe(original);
    expect(context.views.at(-1)).toMatchObject({
      state: {
        type: 'error',
        message: expect.stringContaining('RAR archive browsing is not supported'),
      },
      location: original.panesById.left?.tabsById.tab?.location,
    });
  });

  /** Tauri's `invoke` rejects with a plain `{code, message}` object rather than an `Error`,
   * so a backend failure must still surface its own message instead of a generic fallback. */
  it('surfaces the backend message when the transport rejects with a plain object', async () => {
    const context = setup();
    vi.mocked(context.client.navigatePane).mockRejectedValue({
      code: 'fileLocked',
      message: 'The file is in use by another program.',
    });
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', { providerId: 'local', uri: 'file:///C:' });

    expect(context.views.at(-1)).toMatchObject({
      state: { type: 'error', message: 'The file is in use by another program.' },
    });
  });

  it('presents a folder that fails to open as the current location so back returns to its origin', async () => {
    const context = setup();
    const downloads = {
      providerId: 'local',
      uri: 'file:///home/erik/Downloads',
    } as const;
    const failed = workspace(downloads.uri);
    vi.mocked(context.client.navigatePane).mockRejectedValue({
      code: 'permissionDenied',
      message: 'permission denied',
    });
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValueOnce(failed);
    const onLocationUnavailable = vi.fn();
    const onLocationVisited = vi.fn();
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
      onLocationUnavailable,
      onLocationVisited,
    });

    await controller.navigate('left', downloads);

    expect(onLocationUnavailable).toHaveBeenCalledWith('workspace', downloads);
    expect(onLocationVisited).not.toHaveBeenCalled();
    expect(context.client.dispatchWorkspaceCommand).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'navigateTab',
        navigationMode: 'push',
        location: downloads,
      }),
      expect.any(AbortSignal),
    );
    expect(context.getWorkspace()).toBe(failed);
    expect(context.views.at(-1)).toMatchObject({
      state: { type: 'error', message: 'Permission denied.' },
      location: downloads,
    });

    // Back pops the failed folder, landing on the folder the user came from.
    const home = workspace('file:///home/erik');
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValueOnce(home);
    vi.mocked(context.client.navigatePane).mockImplementationOnce(async (request) =>
      snapshot(request.requestId, 'file:///home/erik', ['Downloads']),
    );

    await controller.back('left');

    expect(context.client.dispatchWorkspaceCommand).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'navigateTab', navigationMode: 'back' }),
      expect.any(AbortSignal),
    );
    expect(context.client.dispatchWorkspaceCommand).toHaveBeenLastCalledWith(
      expect.not.objectContaining({ location: expect.anything() }),
      expect.any(AbortSignal),
    );
    expect(context.views.at(-1)).toMatchObject({
      state: { type: 'loaded' },
      location: { providerId: 'local', uri: 'file:///home/erik' },
    });
  });

  it('keeps the previous location when recording a failed folder in history fails', async () => {
    const context = setup();
    const original = context.getWorkspace();
    const share = { providerId: 'local', uri: 'file:///Volumes/Team%20Files' } as const;
    vi.mocked(context.client.navigatePane).mockRejectedValue(new Error('Share unavailable'));
    vi.mocked(context.client.dispatchWorkspaceCommand).mockRejectedValue(
      new Error('workspace store unavailable'),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', share);

    expect(context.getWorkspace()).toBe(original);
    expect(context.views.at(-1)).toMatchObject({
      state: { type: 'error', message: 'Share unavailable' },
      location: original.panesById.left?.tabsById.tab?.location,
    });
  });

  it('restores the current directory and rejects an explicitly transactional navigation failure', async () => {
    const context = setup();
    vi.mocked(context.client.listDirectory).mockImplementation(async (request) =>
      snapshot(request.requestId, 'file:///home/erik', ['Documents']),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');
    const currentView = context.views.at(-1);
    vi.mocked(context.client.navigatePane).mockRejectedValue(new Error('Path does not exist'));

    await expect(
      controller.navigate('left', { providerId: 'local', uri: 'file:///missing' }, undefined, {
        preserveCurrentOnError: true,
      }),
    ).rejects.toThrow('Path does not exist');

    expect(context.views.at(-1)).toBe(currentView);
    expect(context.getWorkspace().panesById.left?.tabsById.tab?.location.uri).toBe(
      'file:///home/erik',
    );
  });

  it('retries navigatePane once after a transient platform failure', async () => {
    const context = setup();
    const nextLocation = { providerId: 'local', uri: 'file:///home/erik/Documents' } as const;
    vi.mocked(context.client.navigatePane)
      .mockRejectedValueOnce(
        new ApiError(502, {
          code: 'platformOperationFailed',
          message: 'transient provider error',
        }),
      )
      .mockImplementationOnce(async (request) => snapshot(request.requestId, nextLocation.uri, []));
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(
      workspace(nextLocation.uri, nextLocation.providerId),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', nextLocation);

    expect(context.client.navigatePane).toHaveBeenCalledTimes(2);
    expect(context.client.dispatchWorkspaceCommand).toHaveBeenCalledOnce();
    expect(context.views.at(-1)?.state).toEqual({ type: 'loaded' });
  });

  it('resyncs the local workspace revision on a conflict instead of leaving it stale forever', async () => {
    const context = setup();
    const staleWorkspace = context.getWorkspace();
    const resynced = { ...staleWorkspace, revision: staleWorkspace.revision + 1 };
    const conflict = new ApiError(409, {
      code: 'workspaceRevisionConflict',
      message: 'The workspace changed after this view was loaded.',
      details: { workspaceId: staleWorkspace.id, expectedRevision: 1, actualRevision: 2 },
    });
    vi.mocked(context.client.dispatchWorkspaceCommand).mockRejectedValueOnce(conflict);
    vi.mocked(context.client.getWorkspace).mockResolvedValueOnce(resynced);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.navigate('left', {
      providerId: 'local',
      uri: 'file:///home/erik/Documents',
    });

    // The failed navigation still reports an error to the pane...
    expect(context.views.at(-1)?.state).toEqual({
      type: 'error',
      message: 'The workspace changed after this view was loaded.',
    });
    // ...but the local workspace projection is resynced so the *next* command (retry, parent,
    // breadcrumb, ...) uses the correct revision instead of repeating the same conflict forever.
    expect(context.getWorkspace().revision).toBe(resynced.revision);
  });

  it('forwards an optional preferredCursorName on navigate to updatePane', async () => {
    const context = setup();
    const next = workspace('file:///home/erik/Documents');
    const nextLocation = { providerId: 'local', uri: 'file:///home/erik/Documents' } as const;
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(next);
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(request.requestId, nextLocation.uri, ['Projects']),
    );
    const preferredCursorNames: (string | undefined)[] = [];
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view, preferredCursorName) => {
        context.views.push(view);
        preferredCursorNames.push(preferredCursorName);
      },
    });

    await controller.navigate('left', nextLocation, 'Projects');

    expect(preferredCursorNames.at(-1)).toBe('Projects');
  });

  it('asks the backend to resolve back and forward targets', async () => {
    const context = setup();
    vi.mocked(context.client.dispatchWorkspaceCommand)
      .mockResolvedValueOnce(workspace('file:///home'))
      .mockResolvedValueOnce(workspace('file:///home/erik'));
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(request.requestId, request.location.uri, []),
    );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.back('left');
    await controller.forward('left');

    expect(context.client.dispatchWorkspaceCommand).toHaveBeenNthCalledWith(
      1,
      expect.not.objectContaining({ location: expect.anything() }),
      expect.any(AbortSignal),
    );
    expect(context.client.dispatchWorkspaceCommand).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ navigationMode: 'forward' }),
      expect.any(AbortSignal),
    );
  });

  it('does not issue parent navigation at a filesystem root', async () => {
    const context = setup(workspace('file:///'));
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.parent('left');

    expect(context.client.dispatchWorkspaceCommand).not.toHaveBeenCalled();
    expect(context.client.navigatePane).not.toHaveBeenCalled();
  });

  it('cancels superseded work and drops responses that resolve out of order', async () => {
    const context = setup();
    const first = deferred<DirectorySnapshot>();
    const second = deferred<DirectorySnapshot>();
    vi.mocked(context.client.listDirectory)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    const older = controller.load('left');
    const firstSignal = vi.mocked(context.client.listDirectory).mock.calls[0]?.[1];
    const newer = controller.load('left');
    const secondRequestId = vi.mocked(context.client.listDirectory).mock.calls[1]?.[0].requestId;
    second.resolve(snapshot(secondRequestId ?? '', 'file:///home/erik', ['new']));
    await newer;
    first.resolve(snapshot('old', 'file:///home/erik', ['old']));
    await older;

    expect(firstSignal?.aborted).toBe(true);
    expect(context.views.at(-1)?.entries[0]?.name).toBe('new');
  });

  it('rejects an externally delivered snapshot for a stale tab location', async () => {
    const context = setup();
    echoingSnapshot(context.client, 'file:///home/erik', ['current']);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');

    const applied = controller.applySnapshot(
      'left',
      snapshot('stale-reset', 'file:///home/erik/Downloads', ['stale'], { revision: 2 }),
    );

    expect(applied).toBe(false);
    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual(['current']);
  });

  it('keeps the volume capacity when a watcher reset snapshot omits it', async () => {
    const context = setup();
    const capacity = { totalBytes: 1000, availableBytes: 170 };
    echoingSnapshot(context.client, 'file:///home/erik', ['one'], { volumeCapacity: capacity });
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');
    expect(context.views.at(-1)?.volumeCapacity).toEqual(capacity);

    const applied = controller.applySnapshot(
      'left',
      snapshot('reset', 'file:///home/erik', ['one', 'two'], { revision: 2 }),
    );

    expect(applied).toBe(true);
    expect(context.views.at(-1)?.entries).toHaveLength(2);
    expect(context.views.at(-1)?.volumeCapacity).toEqual(capacity);
  });

  it('appends the next page and renders readable errors with retry', async () => {
    const context = setup();
    vi.mocked(context.client.listDirectory)
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['one'], {
          hasMore: true,
          continuationToken: 'next',
        }),
      )
      .mockRejectedValueOnce(new Error('Permission denied'))
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['two']),
      );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    await controller.load('left');
    await controller.loadNextPage('left');
    expect(context.views.at(-1)?.state).toEqual({
      type: 'error',
      message: 'Permission denied',
    });
    await controller.retry('left');

    expect(context.views.at(-1)?.entries[0]?.name).toBe('two');
    expect(vi.mocked(context.client.listDirectory).mock.calls[1]?.[0]).toEqual(
      expect.objectContaining({ continuationToken: 'next' }),
    );
  });

  it('dedupes concurrent loadNextPage calls instead of cancelling and restarting the fetch', async () => {
    const context = setup();
    const page = deferred<DirectorySnapshot>();
    let secondRequestId = '';
    vi.mocked(context.client.listDirectory)
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['one'], {
          hasMore: true,
          continuationToken: 'next',
        }),
      )
      .mockImplementationOnce((request) => {
        secondRequestId = request.requestId;
        return page.promise;
      });
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');

    const firstCall = controller.loadNextPage('left');
    const firstSignal = vi.mocked(context.client.listDirectory).mock.calls[1]?.[1];
    const secondCall = controller.loadNextPage('left');

    expect(vi.mocked(context.client.listDirectory)).toHaveBeenCalledTimes(2);
    expect(firstSignal?.aborted).toBe(false);
    page.resolve(snapshot(secondRequestId, 'file:///home/erik', ['two']));
    await Promise.all([firstCall, secondCall]);

    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual(['one', 'two']);
  });

  it('loadAllPages fetches every remaining page in order', async () => {
    const context = setup();
    vi.mocked(context.client.listDirectory)
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['one'], {
          hasMore: true,
          continuationToken: 'page-2',
        }),
      )
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['two'], {
          hasMore: true,
          continuationToken: 'page-3',
        }),
      )
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['three']),
      );
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');

    await controller.loadAllPages('left');

    expect(vi.mocked(context.client.listDirectory)).toHaveBeenCalledTimes(3);
    expect(context.views.at(-1)?.hasMore).toBe(false);
    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual([
      'one',
      'two',
      'three',
    ]);
  });

  it('a foreground reload re-fetches every already-loaded page of a large directory', async () => {
    // Regression test: operation completion (delete, save) forces a foreground reload. Fetching
    // only page one dropped later entries, so the cursor was pruned onto page one's last entry.
    const context = setup();
    const pages = (request: { requestId: string; continuationToken?: string | null }) =>
      request.continuationToken === 'page-2'
        ? snapshot(request.requestId, 'file:///home/erik', ['two'])
        : snapshot(request.requestId, 'file:///home/erik', ['one'], {
            hasMore: true,
            continuationToken: 'page-2',
          });
    vi.mocked(context.client.listDirectory).mockImplementation(async (request) => pages(request));
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');
    await controller.loadAllPages('left');

    await controller.load('left');

    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual(['one', 'two']);
  });

  it('a reset-delta reload reuses the delivered first page and only fetches later pages', async () => {
    const context = setup();
    const pages = (request: { requestId: string; continuationToken?: string | null }) =>
      request.continuationToken === 'page-2'
        ? snapshot(request.requestId, 'file:///home/erik', ['two'])
        : snapshot(request.requestId, 'file:///home/erik', ['one'], {
            hasMore: true,
            continuationToken: 'page-2',
          });
    vi.mocked(context.client.listDirectory).mockImplementation(async (request) => pages(request));
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');
    await controller.loadAllPages('left');
    vi.mocked(context.client.listDirectory).mockClear();

    await controller.load('left', {
      background: true,
      firstSnapshot: snapshot('backend-request', 'file:///home/erik', ['uno'], {
        hasMore: true,
        continuationToken: 'page-2',
      }),
    });

    const calls = vi.mocked(context.client.listDirectory).mock.calls;
    expect(calls.map(([request]) => request.continuationToken)).toEqual(['page-2']);
    expect(context.views.at(-1)?.entries.map((entry) => entry.name)).toEqual(['uno', 'two']);
  });

  it('loadAllPages stops instead of retrying forever when a page fails', async () => {
    const context = setup();
    vi.mocked(context.client.listDirectory)
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///home/erik', ['one'], {
          hasMore: true,
          continuationToken: 'page-2',
        }),
      )
      .mockRejectedValueOnce(new Error('boom'));
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });
    await controller.load('left');

    await controller.loadAllPages('left');

    expect(vi.mocked(context.client.listDirectory)).toHaveBeenCalledTimes(2);
    expect(context.views.at(-1)?.state).toEqual({ type: 'error', message: 'boom' });
  });

  it('loadAllPages stays pinned to the tab it started for and stops if the active tab changes', async () => {
    // Regression test: switching tabs (e.g. via Ctrl+Tab) while `loadAllPages` is still fetching
    // pages for the previously-active tab must never redirect its remaining fetches, or publish
    // updates, to whichever tab becomes active next — that would corrupt the newly active tab's
    // entries with data computed for a different location.
    const context = setup(workspaceWithTwoTabs('tab-a'));
    const secondPage = deferred<DirectorySnapshot>();
    vi.mocked(context.client.listDirectory)
      .mockImplementationOnce(async (request) =>
        snapshot(request.requestId, 'file:///a', ['one'], {
          hasMore: true,
          continuationToken: 'page-2',
        }),
      )
      .mockImplementationOnce((request) => {
        void request;
        return secondPage.promise;
      });
    const updates: Array<{ paneId: string; tabId: string; view: PaneDirectoryView }> = [];
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (paneId, tabId, view) => updates.push({ paneId, tabId, view }),
    });
    await controller.load('left');

    const allPages = controller.loadAllPages('left');
    const secondRequestId = vi.mocked(context.client.listDirectory).mock.calls[1]?.[0].requestId;
    // Simulate switching to tab-b (e.g. Ctrl+Tab) while tab-a's second page is still in flight.
    context.replaceWorkspace(workspaceWithTwoTabs('tab-b'));
    secondPage.resolve(
      snapshot(secondRequestId ?? '', 'file:///a', ['two'], {
        hasMore: true,
        continuationToken: 'page-3',
      }),
    );
    await allPages;

    // The in-flight fetch for tab-a still completes and publishes to tab-a...
    expect(
      updates
        .filter((update) => update.tabId === 'tab-a')
        .at(-1)
        ?.view.entries.map((e) => e.name),
    ).toEqual(['one', 'two']);
    // ...but the loop stops instead of fetching page-3 for whichever tab is now active, and
    // never publishes anything to tab-b.
    expect(vi.mocked(context.client.listDirectory)).toHaveBeenCalledTimes(2);
    expect(updates.some((update) => update.tabId === 'tab-b')).toBe(false);
  });
});

describe('per-tab isolation', () => {
  it('keys cached views by (pane, tab) so switching tabs never bleeds state', async () => {
    const context = setup(workspaceWithTwoTabs('tab-a'));
    vi.mocked(context.client.listDirectory).mockImplementation(async (request) =>
      snapshot(request.requestId, request.location.uri, [
        request.location.uri === 'file:///a' ? 'a-entry' : 'b-entry',
      ]),
    );
    const updates: Array<{ paneId: string; tabId: string; view: PaneDirectoryView }> = [];
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (paneId, tabId, view) => updates.push({ paneId, tabId, view }),
    });

    await controller.load('left');
    expect(updates.at(-1)?.tabId).toBe('tab-a');
    expect(updates.at(-1)?.view.entries[0]?.name).toBe('a-entry');

    context.replaceWorkspace(workspaceWithTwoTabs('tab-b'));
    await controller.load('left');
    expect(updates.at(-1)?.tabId).toBe('tab-b');
    expect(updates.at(-1)?.view.entries[0]?.name).toBe('b-entry');

    // tab-a's own publish from earlier is untouched by tab-b's later load.
    expect(updates.filter((update) => update.tabId === 'tab-a').at(-1)?.view.entries[0]?.name).toBe(
      'a-entry',
    );
  });

  it('abort() cancels one tab in flight without touching its sibling', async () => {
    const context = setup(workspaceWithTwoTabs('tab-a'));
    const pending = deferred<DirectorySnapshot>();
    vi.mocked(context.client.listDirectory).mockReturnValueOnce(pending.promise);
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
    });

    const loading = controller.load('left');
    const signal = vi.mocked(context.client.listDirectory).mock.calls[0]?.[1];

    controller.abort('left', 'tab-a');
    expect(signal?.aborted).toBe(true);

    pending.resolve(snapshot('irrelevant', 'file:///a', ['a-entry']));
    await loading;

    expect(context.views.at(-1)?.state).toEqual({ type: 'loading' });
  });
});

describe('listingOptionsChanged (task 0270)', () => {
  const base = {
    sort: [{ columnId: 'core.name', direction: 'ascending' as const }],
    columns: [],
    showHidden: false,
    foldersFirst: true,
    viewMode: 'table' as const,
    iconSize: 'medium' as const,
  };

  it('ignores presentation-only differences such as view mode and icon size', () => {
    expect(listingOptionsChanged(base, { ...base, viewMode: 'grid', iconSize: 'large' })).toBe(
      false,
    );
  });

  it('detects sort, hidden-file and folders-first differences', () => {
    expect(
      listingOptionsChanged(base, {
        ...base,
        sort: [{ columnId: 'core.modified', direction: 'descending' }],
      }),
    ).toBe(true);
    expect(listingOptionsChanged(base, { ...base, showHidden: true })).toBe(true);
    expect(listingOptionsChanged(base, { ...base, foldersFirst: false })).toBe(true);
  });
});

describe('remote archive full pass (task 0499)', () => {
  const root = 'archive://sftp%3A%2F%2Fhost%2Fdata%2Flogs.tar.gz!/';
  const destination = { providerId: 'archive', uri: root };

  it('leaves a remote archive root for the folder that holds the archive', () => {
    expect(parentLocation(destination)).toEqual({
      providerId: 'sftp',
      uri: 'sftp://host/data',
    });
    expect(lastPathSegment(destination)).toBe('logs.tar.gz');
  });

  it('shows the scan on the waiting pane and gives up on request', async () => {
    const { client, getWorkspace, replaceWorkspace, views } = setup();
    const controller = createNavigationController({
      client,
      getWorkspace,
      replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => views.push(view),
    });
    vi.mocked(client.navigatePane).mockReturnValue(deferred<DirectorySnapshot>().promise);
    vi.mocked(client.listDirectory).mockReturnValue(deferred<DirectorySnapshot>().promise);
    void controller.navigate('left', destination);
    await Promise.resolve();

    const scan = { scanId: 'scan', bytesRead: 5, totalBytes: 10 };
    controller.applyArchiveScan(
      { providerId: 'archive', uri: 'archive:///other.tar!/' },
      scan,
      false,
    );
    controller.applyArchiveScan(destination, scan, false);
    expect(views.map((view) => view.state)).toEqual([
      { type: 'loading' },
      { type: 'loading', scan: { scanId: 'scan', bytesRead: 5, totalBytes: 10 } },
    ]);

    const signal = vi.mocked(client.navigatePane).mock.calls[0]?.[1];
    void controller.cancelLoading('left');
    await Promise.resolve();
    expect(signal?.aborted).toBe(true);
    // Listing the folder the tab is still in stops the backend's read.
    expect(vi.mocked(client.listDirectory).mock.calls[0]?.[0].location.uri).toBe(
      'file:///home/erik',
    );
  });

  it('shows a file being read on the pane that shows its archive', async () => {
    const { client, getWorkspace, replaceWorkspace, views } = setup(workspace(root, 'archive'));
    const controller = createNavigationController({
      client,
      getWorkspace,
      replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => views.push(view),
    });
    vi.mocked(client.listDirectory).mockImplementation(async (request) =>
      snapshot(request.requestId, root, [], { location: destination }),
    );
    await controller.load('left');
    const file = { providerId: 'archive', uri: `${root}dir/big.log` };
    const scan = { scanId: 'scan', bytesRead: 5, totalBytes: 10 };

    controller.applyArchiveScan(file, scan, false);
    expect(views.at(-1)?.readingArchive).toEqual([scan]);
    controller.applyArchiveScan(file, scan, true);
    expect(views.at(-1)?.readingArchive).toBeUndefined();

    // Two passes at once: the end of one leaves the other, and Cancel stops what is left.
    const other = { scanId: 'other', bytesRead: 1, totalBytes: 10 };
    controller.applyArchiveScan(file, scan, false);
    controller.applyArchiveScan(file, other, false);
    controller.applyArchiveScan(file, scan, true);
    expect(views.at(-1)?.readingArchive).toEqual([other]);
    const cancelOperation = vi.fn(async () => undefined);
    client.cancelOperation = cancelOperation;
    await controller.cancelReading('left');
    expect(cancelOperation.mock.calls).toEqual([['other']]);
  });
});

describe('entering the folder of a vault', () => {
  const folder = { providerId: 'local', uri: 'file:///home/erik/safe' };
  const cleartext = { providerId: 'vault', uri: 'vault://abc/' };

  function enter(onLockedVault: (paneId: PaneId, target: Location) => void) {
    const context = setup();
    vi.mocked(context.client.navigatePane).mockImplementation(async (request) =>
      snapshot(
        request.requestId,
        request.location.uri,
        request.location.uri === folder.uri ? ['vault.cryptomator', 'masterkey.cryptomator'] : [],
        {
          location: request.location,
          entries: (request.location.uri === folder.uri
            ? ['vault.cryptomator', 'masterkey.cryptomator']
            : []
          ).map((name) => ({
            id: name as EntryId,
            location: { providerId: 'local', uri: `${folder.uri}/${name}` },
            name,
            kind: 'file' as const,
            hidden: false,
            readOnly: false,
            metadataRevision: 1,
          })),
        },
      ),
    );
    vi.mocked(context.client.dispatchWorkspaceCommand).mockResolvedValue(workspace());
    const controller = createNavigationController({
      client: context.client,
      getWorkspace: context.getWorkspace,
      replaceWorkspace: context.replaceWorkspace,
      updatePane: (_paneId, _tabId, view) => context.views.push(view),
      onLockedVault,
    });
    return { context, controller };
  }

  it('stays put and asks to unlock while the vault is locked', async () => {
    setUnlockedVaults([]);
    const onLockedVault = vi.fn();
    const { context, controller } = enter(onLockedVault);

    await controller.navigate('left', folder);

    expect(onLockedVault).toHaveBeenCalledWith('left', folder);
    expect(context.client.dispatchWorkspaceCommand).not.toHaveBeenCalled();
  });

  it('opens the vault instead once it is unlocked', async () => {
    setUnlockedVaults([{ location: cleartext, folder }]);
    const onLockedVault = vi.fn();
    const { context, controller } = enter(onLockedVault);

    await controller.navigate('left', folder);

    expect(onLockedVault).not.toHaveBeenCalled();
    expect(context.client.dispatchWorkspaceCommand).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ location: cleartext }),
      expect.anything(),
    );
    setUnlockedVaults([]);
  });
});
