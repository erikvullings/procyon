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

  it('asks for a decision with priority', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));

    expect(say).toHaveBeenCalledWith('Copy needs your decision', { priority: true });
  });

  for (const state of ['running', 'paused', 'cancelled'] as const) {
    it(`drops a pending decision request once the operation is ${state} again`, () => {
      const announcer = createOperationAnnouncer(say);
      announcer.observe(['op-1'], states(), states(operation('running')));
      announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));
      announcer.observe(['op-1'], states(), states(operation(state)));
      vi.advanceTimersByTime(5000);

      expect(spoken()).toEqual(['Copy started']);
    });
  }

  it('asks again after a decision that was followed by a pause', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));
    announcer.observe(['op-1'], states(), states(operation('paused')));
    vi.advanceTimersByTime(3000);
    announcer.observe(['op-1'], states(), states(operation('waitingForConflictResolution')));

    expect(spoken()).toEqual(['Copy needs your decision', 'Copy needs your decision']);
  });

  const failure = { code: 'permissionDenied', message: 'denied' } as const;

  for (const [when, earlier] of [
    ['at once', 0],
    ['while rate limited', 1],
  ] as const) {
    it(`includes a failure reason that arrives after the state, ${when}`, () => {
      const announcer = createOperationAnnouncer(say);
      if (earlier === 1) announcer.observe(['op-1'], states(), states(operation('running')));
      const failed = states(operation('failed'));
      announcer.observe(['op-1'], states(), failed);
      vi.advanceTimersByTime(50);
      announcer.observe(['op-1'], failed, { ...failed, failuresById: { 'op-1': failure } });
      vi.advanceTimersByTime(3000);

      const failures = spoken().filter((text) => text.startsWith('Copy failed'));
      expect(failures).toHaveLength(1);
      expect(failures[0]).toContain(': ');
    });
  }

  it('says a failure without a reason after a short wait', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('failed')));
    vi.advanceTimersByTime(500);

    expect(spoken()).toEqual(['Copy failed']);
  });

  it('forgets a finished operation without ever repeating it', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('completed')));
    expect(announcer.trackedCount()).toBe(0);
    vi.advanceTimersByTime(3000);
    // Dismissed and then replayed: the previous state no longer holds it.
    announcer.observe(['op-1'], states(), states(operation('completed')));
    vi.advanceTimersByTime(3000);

    expect(spoken()).toEqual(['Copy completed']);
  });

  it('forgets a cancelled operation', () => {
    const announcer = createOperationAnnouncer(say);
    announcer.observe(['op-1'], states(), states(operation('running')));
    announcer.observe(['op-1'], states(), states(operation('cancelled')));

    expect(announcer.trackedCount()).toBe(0);
  });
});
