import { describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import type { EntryId, Location, PaneId } from '../models';
import { createShellState } from './shell-state';
import { createTerminalHostBridge } from './terminal-host-bridge';
import { appStateWithWorkspace } from './test-app-state';

const LOCAL: Location = { providerId: 'local', uri: 'file:///home/me' };

function entry(name: string, kind: 'file' | 'directory') {
  return {
    id: name as EntryId,
    name,
    kind,
    location: { providerId: 'local', uri: `${LOCAL.uri}/${name}` },
  };
}

function setup() {
  const shellState = createShellState(new MockFileManagerClient());
  shellState.appState = appStateWithWorkspace({
    id: 'ws',
    activePaneId: 'left',
    paneOrder: ['left', 'right'],
    panesById: { left: { activeTabId: 't1' }, right: { activeTabId: 't2' } },
  });
  const navigate = vi.fn().mockResolvedValue(undefined);
  shellState.navigation = { navigate } as unknown as typeof shellState.navigation;
  shellState.directories.set('left:t1', {
    location: LOCAL,
    entries: [entry('b.txt', 'file'), entry('docs', 'directory'), entry('a.txt', 'file')],
  } as never);
  shellState.directories.set('right:t2', {
    location: { providerId: 'local', uri: 'file:///srv' },
    entries: [],
  } as never);
  shellState.selections.set('left:t1', { selectedEntryIds: ['docs'] } as never);
  const bridge = createTerminalHostBridge({
    shellState,
    activeDirectory: () => ({ paneId: 'left' as PaneId, location: LOCAL }),
    activeTabKey: (paneId) => `${paneId}:${paneId === 'left' ? 't1' : 't2'}`,
  });
  return { bridge, navigate };
}

describe('terminal host bridge', () => {
  it('moves the active pane to the folder the terminal shell changed to', () => {
    const { bridge, navigate } = setup();

    bridge.followFolder('local', '/home/me/docs');

    expect(navigate).toHaveBeenCalledWith('left', {
      providerId: 'local',
      uri: expect.stringContaining('/home/me/docs'),
    });
  });

  it('ignores a folder change on another host or to the folder already shown', () => {
    const { bridge, navigate } = setup();

    bridge.followFolder('sftp://other', '/x');
    bridge.followFolder('local', '/home/me');

    expect(navigate).not.toHaveBeenCalled();
  });

  it('lists the shown folder as completion names with a trailing slash on folders', async () => {
    const { bridge } = setup();

    await expect(bridge.folderNames(LOCAL)).resolves.toEqual(['b.txt', 'docs/', 'a.txt']);
  });

  it('describes the active pane to the assistant: sorted listing, selection, other folder', () => {
    const { bridge } = setup();

    expect(bridge.paneContext()).toEqual({
      listing: ['a.txt', 'b.txt', 'docs/'],
      selected: ['docs/'],
      otherFolder: 'file:///srv',
    });
  });
});
