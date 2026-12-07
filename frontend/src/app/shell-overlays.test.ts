import { describe, expect, it } from 'vitest';

import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import { setRequest } from './requests';
import { renderShellDialogs } from './shell-chrome';
import { type ShellOverlaysContext, shellOverlays } from './shell-overlays';
import { createShellState } from './shell-state';

function context(): ShellOverlaysContext {
  const client = new MockFileManagerClient();
  const shellState = createShellState(client);
  return {
    shellState,
    client,
    pendingDelete: undefined,
    appDialogsContext: {} as ShellOverlaysContext['appDialogsContext'],
    contextMenu: undefined,
    semanticEnrolmentRequest: undefined,
    currentSettings: undefined,
    currentWorkspace: undefined,
    availableAppUpdate: undefined,
    actionsWiring: {} as ShellOverlaysContext['actionsWiring'],
    knowledgeWiring: {} as ShellOverlaysContext['knowledgeWiring'],
    treeWiring: {} as ShellOverlaysContext['treeWiring'],
    terminal: {
      paneContext: () => ({ listing: [], selected: [] }),
      folderNames: () => Promise.resolve([]),
      models: {} as ShellOverlaysContext['terminal']['models'],
      followFolder: () => undefined,
      toggle: () => undefined,
    },
    activeDirectory: () => undefined,
    activeTabKey: (paneId) => `${paneId}:tab`,
    updateLocationSettings: () => Promise.resolve(),
    openNewFromTemplate: () => undefined,
    checksumDialogButtons: () => [],
    duplicateDialogButtons: () => [],
  };
}

describe('shellOverlays', () => {
  it('lists every overlay once, in drawing order, with unique ids', () => {
    const ids = shellOverlays(context()).map((dialog) => dialog.id);

    expect(new Set(ids).size).toBe(ids.length);
    expect(ids[0]).toBe('TerminalDrawer');
    expect(ids.at(-1)).toBe('DuplicateModal');
    expect(ids).toEqual(
      expect.arrayContaining(['CommandPalette', 'DirectoryContextMenu', 'ChecksumModal']),
    );
  });

  it('skips the terminal outside the desktop runtime without drawing it', () => {
    const ctx = context();
    const terminal = shellOverlays(ctx).find((dialog) => dialog.id === 'TerminalDrawer');

    expect(terminal?.when?.()).toBe(false);
  });

  it('shows the clipboard message only while there is one', () => {
    const ctx = context();
    const message = shellOverlays(ctx).find((dialog) => dialog.id === 'ClipboardMessage');
    expect(message?.when?.()).toBe(false);

    setRequest(ctx.shellState, 'clipboardMessage', 'Nothing to paste');

    expect(message?.when?.()).toBe(true);
    expect(
      JSON.stringify(
        renderShellDialogs(shellOverlays(ctx).filter((d) => d.id === 'ClipboardMessage')),
      ),
    ).toContain('Nothing to paste');
  });
});
