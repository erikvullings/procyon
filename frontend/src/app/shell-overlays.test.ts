import { describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import { setOverlay } from './overlays';
import { setUi } from './panels';
import { setRequest } from './requests';
import type { createSettingsWiring } from './settings-wiring';
import { renderShellDialogs } from './shell-chrome';
import { type ShellOverlaysContext, shellIntro, shellOverlays } from './shell-overlays';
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
      permissions: { list: () => Promise.resolve([]), remove: () => Promise.resolve() },
      remember: () => Promise.resolve(),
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

describe('shellIntro', () => {
  function intro() {
    const ctx = context();
    const onConnectFirstRunCloud = vi.fn();
    const dialogs = shellIntro({
      shellState: ctx.shellState,
      client: ctx.client,
      knowledgeWiring: ctx.knowledgeWiring,
      settingsWiring: {} as ReturnType<typeof createSettingsWiring>,
      onConnectFirstRunCloud,
    });
    return { ctx, dialogs, onConnectFirstRunCloud };
  }

  it('draws the walkthrough panel only while its overlay is open', () => {
    const { ctx, dialogs } = intro();
    const panel = dialogs.find((dialog) => dialog.id === 'WalkthroughPanel');
    expect(panel?.when?.()).toBe(false);

    setOverlay(ctx.shellState, 'walkthroughs', true);

    expect(panel?.when?.()).toBe(true);
  });

  it('draws the invitation only while it is pending and keeps model discovery always mounted', () => {
    const { ctx, dialogs } = intro();
    const invitation = dialogs.find((dialog) => dialog.id === 'WalkthroughInvitation');
    expect(invitation?.when?.()).toBe(false);

    setUi(ctx.shellState, 'walkthroughInvitationVisible', true);

    expect(invitation?.when?.()).toBe(true);
    expect(dialogs.find((dialog) => dialog.id === 'LlmDiscovery')?.when).toBeUndefined();
  });
});
