import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { setLocale } from '../../i18n';
import type { Operation, OperationState } from '../../models';
import { createOperationAnnouncer } from './operation-announcer';
import { createOperationsState, type OperationCentreState } from './operation-state';

const say = vi.fn<(text: string, options?: { assertive?: boolean }) => void>();

function operation(state: OperationState, id = 'op-1'): Operation {
  return {
    id,
    kind: 'copy',
    state,
    createdAt: '2026-01-01T00:00:00Z',
    sources: [],
    progress: { completedBytes: 0, completedItems: 0 },
    conflictPolicy: 'ask',
  };
}

function states(...operations: Operation[]): OperationCentreState {
  return createOperationsState(operations);
}

const spoken = (): string[] => say.mock.calls.map((call) => call[0]);

beforeEach(() => {
  vi.useFakeTimers();
  setLocale('en');
  say.mockClear();
});

afterEach(() => vi.useRealTimers());

describe('operation announcements', () => {
  it('announces the start once, however often the operation progresses', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('queued')));
    vi.advanceTimersByTime(3000);
    announcer.observe(['op-1'], states(operation('queued')), states(operation('running')));
    announcer.observe(['op-1'], states(operation('running')), states(operation('running')));
    announcer.observe(['op-1'], states(operation('running')), states(operation('paused')));
    vi.advanceTimersByTime(3000);

    expect(spoken()).toEqual(['Copy started']);
  });

  it('announces completion politely and a failure assertively', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1', 'op-2'], states(), {
      ...states(operation('completed'), operation('failed', 'op-2')),
      failuresById: { 'op-2': { code: 'permissionDenied', message: 'denied' } },
    });

    expect(say).toHaveBeenCalledWith('Copy completed', undefined);
    const failure = say.mock.calls.find((call) => call[1]?.assertive === true);
    expect(failure?.[0]).toContain('Copy failed');
    expect(say.mock.calls.filter((call) => call[1]?.assertive === true)).toHaveLength(1);
  });

  it('asks for a decision every time an operation starts waiting for one', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('running')));
    vi.advanceTimersByTime(3000);
    announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));
    vi.advanceTimersByTime(3000);
    announcer.observe(['op-1'], states(), states(operation('running')));
    vi.advanceTimersByTime(3000);
    announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));

    expect(spoken()).toEqual([
      'Copy started',
      'Copy needs your decision',
      'Copy needs your decision',
    ]);
  });

  it('says at most one thing per operation in two seconds, and then the latest', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('running')));
    announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));
    announcer.observe(['op-1'], states(), states(operation('completed')));
    expect(spoken()).toEqual(['Copy started']);

    vi.advanceTimersByTime(1999);
    expect(spoken()).toEqual(['Copy started']);
    vi.advanceTimersByTime(1);
    expect(spoken()).toEqual(['Copy started', 'Copy completed']);
  });

  it('keeps operations apart', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(
      ['op-1', 'op-2'],
      states(),
      states(operation('running'), operation('running', 'op-2')),
    );

    expect(spoken()).toEqual(['Copy started', 'Copy started']);
  });

  it('stays quiet about an operation that had already ended', () => {
    const announcer = createOperationAnnouncer(say);
    const done = states(operation('completed'));
    announcer.observe(['op-1'], done, done);

    expect(say).not.toHaveBeenCalled();
  });
});
