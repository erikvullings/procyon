import { describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import {
  withComparisonBatch,
  withComparisonStarted,
} from '../features/comparison/comparison-state';
import type { BackendEvent, EntryId, PaneId } from '../models';
import { type BackendEventContextDeps, createBackendEventContext } from './backend-event-context';
import { isOverlayOpen, setOverlay } from './overlays';
import { createShellState } from './shell-state';
import { appStateWithWorkspace } from './test-app-state';

function setup() {
  const shellState = createShellState(new MockFileManagerClient());
  shellState.appState = appStateWithWorkspace({ id: 'ws-1', revision: 7, panesById: {} });
  const deps = {
    shellState,
    opsWiring: {} as BackendEventContextDeps['opsWiring'],
    settingsWiring: {} as BackendEventContextDeps['settingsWiring'],
    applyChecksumState: vi.fn(),
    applyRemoteWorkspaceSnapshot: vi.fn(),
    applyDelta: vi.fn(),
    refetchAffectedPanes: vi.fn(),
    activeDirectory: vi.fn(() => undefined),
    activeTabKey: (paneId: PaneId) => `${paneId}:tab`,
  } satisfies BackendEventContextDeps;
  return { shellState, deps, context: createBackendEventContext(deps) };
}

describe('createBackendEventContext', () => {
  it('reads the workspace identity and the live tree values through state()', () => {
    const { context } = setup();

    expect(context.state().workspaceId).toBe('ws-1');
    expect(context.state().workspaceRevision).toBe(7);
    expect(context.state().operations.byId).toEqual({});
  });

  it('hands pending operation events out once and starts a new batch', () => {
    const { context, shellState } = setup();
    const event = { eventId: 1 } as BackendEvent;

    context.pushPendingOperationEvent(event);
    expect(shellState.pendingOperationEvents).toEqual([event]);

    expect(context.clearPendingOperationEvents()).toEqual([event]);
    expect(shellState.pendingOperationEvents).toEqual([]);
  });

  it('closes the activity popover when the last operation and indexing job are gone', () => {
    const { context, shellState } = setup();
    setOverlay(shellState, 'activity', true);

    context.setOperations(context.state().operations);

    expect(isOverlayOpen(shellState, 'activity')).toBe(false);
  });

  it('selects the entries a finished comparison marks as different', () => {
    const { context, shellState } = setup();
    const left = { providerId: 'local', uri: 'file:///left' };
    const entry = (name: string) => ({
      id: name as EntryId,
      name,
      location: { providerId: 'local', uri: `file:///left/${name}` },
    });
    shellState.directories.set('left:tab', { entries: [entry('a'), entry('b')] } as never);
    const started = withComparisonStarted({
      comparisonId: 'c1',
      criteria: 'nameOnly',
      leftRoot: left,
      rightRoot: { providerId: 'local', uri: 'file:///right' },
      leftPaneId: 'left' as PaneId,
      rightPaneId: 'right' as PaneId,
    });
    const comparison = withComparisonBatch(
      started,
      'c1',
      [
        { relativePath: 'a', status: 'onlyLeft' },
        { relativePath: 'b', status: 'identical' },
      ],
      true,
      0,
    );

    context.markComparisonDifferences(comparison);

    expect(shellState.selections.get('left:tab')?.selectedEntryIds).toEqual(['a']);
  });

  it('delegates delta and refetch work to the shell helpers it was given', () => {
    const { context, deps } = setup();

    context.applyDelta('left' as PaneId, { type: 'reset' } as never);
    context.refetchAffectedPanes('left' as PaneId);

    expect(deps.applyDelta).toHaveBeenCalledWith('left', { type: 'reset' });
    expect(deps.refetchAffectedPanes).toHaveBeenCalledWith('left');
  });
});
