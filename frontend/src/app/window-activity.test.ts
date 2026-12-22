import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import type { PaneId } from '../models';
import { createShellState } from './shell-state';
import { appStateWithWorkspace } from './test-app-state';
import { createWindowActivity } from './window-activity';

function setup() {
  const shellState = createShellState(new MockFileManagerClient());
  shellState.appState = appStateWithWorkspace({ id: 'ws', activePaneId: 'left', panesById: {} });
  const refreshVolumes = vi.fn().mockResolvedValue(undefined);
  const refreshNetworkHosts = vi.fn().mockResolvedValue(undefined);
  shellState.workspaceController = {
    refreshVolumes,
    refreshNetworkHosts,
  } as unknown as typeof shellState.workspaceController;
  const refetchAffectedPanes = vi.fn();
  const activatePane = vi.fn().mockResolvedValue(undefined);
  const activity = createWindowActivity({ shellState, refetchAffectedPanes, activatePane });
  return {
    shellState,
    refreshVolumes,
    refreshNetworkHosts,
    refetchAffectedPanes,
    activatePane,
    activity,
  };
}

describe('window activity', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  it('revalidates the folders and focuses the active pane when the window regains focus', () => {
    const { shellState, refetchAffectedPanes, refreshVolumes, activity } = setup();
    const focusPane = vi.fn();
    shellState.focusPane = focusPane;
    activity.start();

    window.dispatchEvent(new Event('focus'));

    expect(refreshVolumes).toHaveBeenCalled();
    expect(refetchAffectedPanes).toHaveBeenCalledWith(undefined, { background: true });
    expect(focusPane).toHaveBeenCalledWith('left' satisfies PaneId);
    activity.stop();
  });

  it('activates the pane itself when no pane focus callback is registered yet', () => {
    const { activatePane, shellState, activity } = setup();
    activity.start();

    window.dispatchEvent(new Event('focus'));

    expect(activatePane).toHaveBeenCalledWith(shellState.client, 'left');
    activity.stop();
  });

  it('throttles focus-triggered revalidation bursts', () => {
    const { refetchAffectedPanes, activity } = setup();
    activity.start();

    window.dispatchEvent(new Event('focus'));
    window.dispatchEvent(new Event('focus'));
    expect(refetchAffectedPanes).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(2_500);
    window.dispatchEvent(new Event('focus'));
    expect(refetchAffectedPanes).toHaveBeenCalledTimes(2);
    activity.stop();
  });

  it('keeps the focus inside an open modal instead of revalidating', () => {
    const { refetchAffectedPanes, activity } = setup();
    document.body.innerHTML =
      '<div class="modal active" aria-modal="true"><button id="ok">OK</button></div>';
    activity.start();

    window.dispatchEvent(new Event('focus'));

    expect(document.activeElement?.id).toBe('ok');
    expect(refetchAffectedPanes).not.toHaveBeenCalled();
    activity.stop();
  });

  it('polls the volumes while visible and stops polling after stop()', () => {
    const { refreshVolumes, refreshNetworkHosts, activity } = setup();
    activity.start();

    vi.advanceTimersByTime(10_000);
    expect(refreshVolumes).toHaveBeenCalledTimes(1);
    expect(refreshNetworkHosts).toHaveBeenCalledTimes(1);

    activity.stop();
    vi.advanceTimersByTime(30_000);
    expect(refreshVolumes).toHaveBeenCalledTimes(1);
  });
});
