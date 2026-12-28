import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import type { MutableEventStreamStatus } from '../api/events/event-stream';
import type { EntrySummary, Location } from '../models';
import type { DirectoryTreeSettings } from '../models/settings';
import { AppShell } from './app-shell';

class TestEventSource extends EventTarget {
  close(): void {}
}

let root: HTMLDivElement;

beforeEach(() => {
  vi.stubGlobal('EventSource', TestEventSource);
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  vi.restoreAllMocks();
  m.mount(root, null);
  root.remove();
});

const folder = (name: string, id = name): EntrySummary => ({
  id,
  location: { providerId: 'file', uri: `mock:///${name}` },
  name,
  kind: 'directory',
  hidden: false,
  readOnly: false,
  metadataRevision: 1,
});

const rowNames = (): string[] =>
  [...root.querySelectorAll('.fm-directory-tree .fm-tree-row-name')].map(
    (row) => row.textContent ?? '',
  );

async function openTree(client: MockFileManagerClient): Promise<HTMLElement> {
  m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
  await vi.waitFor(() => expect(root.textContent).toContain('Documents'));
  root.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', altKey: true, bubbles: true }));
  m.redraw.sync();
  await vi.waitFor(() => expect(root.querySelector('.fm-directory-tree')).not.toBeNull());
  return root.querySelector<HTMLElement>('.fm-directory-tree') as HTMLElement;
}

function press(tree: HTMLElement, key: string): void {
  tree.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
  m.redraw.sync();
}

async function remember(
  client: MockFileManagerClient,
  directoryTree: DirectoryTreeSettings,
): Promise<void> {
  await client.updateSettings({ ...(await client.getSettings()), directoryTree });
}

/** Lists the root's subfolders from a list the test can change. */
function stubRootChildren(client: MockFileManagerClient, children: () => EntrySummary[]): void {
  vi.spyOn(client, 'listDirectoryChildren').mockImplementation(async (location: Location) =>
    location.uri === 'mock:///' ? children() : [],
  );
}

function changed(client: MockFileManagerClient, uri: string): void {
  client.emit({
    eventId: 1_000,
    timestamp: '2026-01-01T00:00:00.000Z',
    payload: { type: 'directory.changed', location: { providerId: 'file', uri } },
  });
}

describe('directory tree sidebar (task 0517)', () => {
  it('watches open folders and shows subfolders created and deleted on disk', async () => {
    const client = new MockFileManagerClient();
    let children = [folder('alpha'), folder('beta')];
    stubRootChildren(client, () => children);
    const watch = vi.spyOn(client, 'setDirectoryWatches');
    const tree = await openTree(client);

    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha', 'beta']));
    await vi.waitFor(() =>
      expect(watch.mock.lastCall?.[0].locations.map((location) => location.uri)).toEqual([
        'mock:///',
      ]),
    );
    press(tree, 'ArrowDown');

    children = [folder('alpha'), folder('beta'), folder('gamma')];
    changed(client, 'mock:///');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha', 'beta', 'gamma']));
    expect(tree.querySelector('.fm-tree-row-focused')?.textContent).toContain('alpha');

    children = [folder('alpha')];
    changed(client, 'mock:///');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha']));

    root.querySelector<HTMLButtonElement>('.fm-directory-tree-close')?.click();
    m.redraw.sync();
    await vi.waitFor(() => expect(watch.mock.lastCall?.[0].locations).toEqual([]));
  });

  it('remembers what was open and opens it again after a restart', async () => {
    const client = new MockFileManagerClient();
    stubRootChildren(client, () => [folder('alpha')]);
    const tree = await openTree(client);
    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha']));

    await vi.waitFor(
      async () =>
        expect((await client.getSettings()).directoryTree.expanded).toEqual([
          { root: 'mock:///', uris: ['mock:///'] },
        ]),
      { timeout: 3_000 },
    );

    m.mount(root, null);
    await openTree(client);
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha']));
  });

  it('switches to all locations, with each group expandable', async () => {
    const client = new MockFileManagerClient();
    const settings = await client.getSettings();
    await client.updateSettings({
      ...settings,
      favouriteLocations: [
        { label: 'Big', location: { providerId: 'file', uri: 'mock:///large/10000' } },
      ],
    });
    const tree = await openTree(client);

    root.querySelector<HTMLButtonElement>('.fm-directory-tree-all')?.click();
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(rowNames()).toEqual(['Favourites', 'Volumes', 'Connections', 'Open archives']);
    });
    expect((await client.getSettings()).directoryTree.allLocations).toBe(true);

    press(tree, 'Home');
    press(tree, 'ArrowRight');
    expect(rowNames().slice(0, 2)).toEqual(['Favourites', 'Big']);
    press(tree, 'ArrowDown');
    press(tree, 'ArrowRight');

    await vi.waitFor(() => expect(rowNames()).toContain('folder-0000000'));
    // 10 000 subfolders, yet only a screenful of rows.
    expect(rowNames().length).toBeLessThan(50);
  });

  it('lists a folder again when it is expanded again', async () => {
    const client = new MockFileManagerClient();
    let inside = [folder('one')];
    vi.spyOn(client, 'listDirectoryChildren').mockImplementation(async (location: Location) => {
      if (location.uri === 'mock:///') return [folder('alpha')];
      return location.uri === 'mock:///alpha' ? inside : [];
    });
    const tree = await openTree(client);
    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha']));
    press(tree, 'ArrowDown');
    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha', 'one']));
    press(tree, 'ArrowLeft');

    inside = [folder('two')];
    press(tree, 'ArrowRight');

    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha', 'two']));
  });

  it('keeps remembering a folder that could not be listed at restore', async () => {
    const client = new MockFileManagerClient();
    await remember(client, {
      allLocations: false,
      expanded: [{ root: 'mock:///', uris: ['mock:///', 'mock:///alpha'] }],
    });
    const listed = vi
      .spyOn(client, 'listDirectoryChildren')
      .mockImplementation(async (location: Location) => {
        if (location.uri === 'mock:///') return [folder('alpha'), folder('beta')];
        if (location.uri === 'mock:///beta') return [];
        throw new Error('offline');
      });
    const tree = await openTree(client);
    await vi.waitFor(() =>
      expect(listed.mock.calls.map(([location]) => location.uri)).toContain('mock:///alpha'),
    );
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha', 'beta']));
    // A change elsewhere is saved, and must not take the unreachable folder with it.
    press(tree, 'End');
    press(tree, 'ArrowRight');

    await vi.waitFor(
      async () =>
        expect((await client.getSettings()).directoryTree.expanded).toEqual([
          { root: 'mock:///', uris: ['mock:///', 'mock:///alpha', 'mock:///beta'] },
        ]),
      { timeout: 3_000 },
    );
  });

  it('does not connect to remote folders by itself at startup', async () => {
    const client = new MockFileManagerClient();
    const remote = 'sftp://nas/';
    const settings = await client.getSettings();
    await client.updateSettings({
      ...settings,
      favouriteLocations: [{ label: 'Nas', location: { providerId: 'sftp', uri: remote } }],
      directoryTree: {
        allLocations: true,
        expanded: [{ root: 'all', uris: [remote, `${remote}media`, 'tree-group://favourites'] }],
      },
    });
    const listed = vi
      .spyOn(client, 'listDirectoryChildren')
      .mockImplementation(async (location: Location) => {
        const under = (name: string): EntrySummary => ({
          ...folder(name),
          location: { providerId: 'sftp', uri: `${location.uri.replace(/\/$/u, '')}/${name}` },
        });
        if (location.uri === remote) return [under('media')];
        return location.uri === `${remote}media` ? [under('films')] : [];
      });
    const tree = await openTree(client);
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(rowNames()).toContain('Nas');
    });
    await new Promise((resolve) => setTimeout(resolve, 700));
    expect(listed).not.toHaveBeenCalled();
    expect((await client.getSettings()).directoryTree.expanded[0]?.uris).toContain(remote);

    // Opening it opens what was open below it too.
    press(tree, 'Home');
    press(tree, 'ArrowDown');
    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(rowNames()).toContain('films'));
  });

  it('saves what was open when the window closes at once', async () => {
    const client = new MockFileManagerClient();
    stubRootChildren(client, () => [folder('alpha')]);
    const tree = await openTree(client);
    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(rowNames()).toEqual(['/', 'alpha']));
    const saved = vi.spyOn(client, 'updateSettings');

    m.mount(root, null);

    await vi.waitFor(() =>
      expect(saved.mock.lastCall?.[0].directoryTree.expanded).toEqual([
        { root: 'mock:///', uris: ['mock:///'] },
      ]),
    );
  });

  it('asks for its watches again after the event stream reconnects', async () => {
    const client = new MockFileManagerClient();
    stubRootChildren(client, () => [folder('alpha')]);
    const watch = vi.spyOn(client, 'setDirectoryWatches');
    const tree = await openTree(client);
    press(tree, 'ArrowRight');
    await vi.waitFor(() => expect(watch.mock.lastCall?.[0].locations).toHaveLength(1));
    watch.mockClear();

    const connection = client.connection as MutableEventStreamStatus;
    connection.set('reconnecting');
    connection.set('open');

    await vi.waitFor(() => expect(watch.mock.lastCall?.[0].locations).toHaveLength(1));
  });
});
