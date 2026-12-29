import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { setLocale } from '../../i18n';
import type { BackendEvent, Operation } from '../../models';
import { OperationCentre } from './operation-centre';
import {
  createOperationsState,
  mergeOperationHistory,
  reduceOperationEvents,
  transitionOperationState,
} from './operation-state';

const operation = (state: Operation['state'], id: string = state): Operation => ({
  id,
  kind: 'copy',
  state,
  sources: [],
  destination: { providerId: 'local', uri: 'file:///Archive' },
  progress: {
    completedItems: 2,
    totalItems: 4,
    completedBytes: 1_024,
    totalBytes: 2_048,
    bytesPerSecond: 512,
    currentEntry: {
      id: 'report',
      location: { providerId: 'local', uri: 'file:///Documents/report.pdf' },
    },
  },
  conflictPolicy: 'ask',
  createdAt: '2026-07-31T10:00:00Z',
});

const event = (eventId: number, payload: BackendEvent['payload']): BackendEvent => ({
  eventId,
  timestamp: '2026-07-31T10:00:00Z',
  payload,
});

describe('operation progress reducer', () => {
  it('restores history without overwriting a newer event snapshot', () => {
    const current = createOperationsState([
      { ...operation('completed', 'same'), completedAt: '2026-07-31T10:01:00Z' },
    ]);
    const merged = mergeOperationHistory(current, [
      operation('running', 'same'),
      operation('failed', 'dismissed'),
    ]);

    expect(merged.byId.same?.state).toBe('completed');
    expect(merged.byId.dismissed?.state).toBe('failed');
  });

  it('restores why a failed operation failed from history', () => {
    const failure = { code: 'permissionDenied', message: 'permission denied' };
    const merged = mergeOperationHistory(createOperationsState(), [
      { ...operation('failed', 'old'), failure },
    ]);

    expect(merged.failuresById.old).toEqual(failure);
  });

  it('batches realistically interleaved operation events without assuming group order', () => {
    const initial = createOperationsState([operation('queued', 'a'), operation('running', 'b')]);
    const next = reduceOperationEvents(initial, [
      event(1, {
        type: 'operation.progress',
        operationId: 'b',
        progress: { completedItems: 3, completedBytes: 1_536, bytesPerSecond: 600 },
      }),
      event(2, { type: 'operation.stateChanged', operationId: 'a', state: 'running' }),
      event(3, {
        type: 'operation.progress',
        operationId: 'a',
        progress: { completedItems: 1, completedBytes: 256 },
      }),
      event(4, {
        type: 'operation.completed',
        operation: {
          ...operation('completed', 'b'),
          undo: { available: true },
        },
      }),
    ]);

    expect(next.byId.a).toMatchObject({ state: 'running', progress: { completedItems: 1 } });
    expect(next.byId.b).toMatchObject({
      state: 'completed',
      progress: { completedItems: 2 },
      undo: { available: true },
    });
  });

  it('retains failure details and ignores progress for unknown operations', () => {
    const next = reduceOperationEvents(createOperationsState([operation('running', 'a')]), [
      event(1, {
        type: 'operation.progress',
        operationId: 'missing',
        progress: { completedItems: 9, completedBytes: 9 },
      }),
      event(2, {
        type: 'operation.failed',
        operationId: 'a',
        code: 'permissionDenied',
        message: 'Could not copy report.pdf.',
        details: { reason: 'Permission denied' },
      }),
    ]);

    expect(next.byId.missing).toBeUndefined();
    expect(next.byId.a?.state).toBe('failed');
    expect(next.failuresById.a).toEqual({
      code: 'permissionDenied',
      message: 'Could not copy report.pdf.',
      details: { reason: 'Permission denied' },
    });
  });

  it('preserves planned totals across incremental progress and pause/resume transitions', () => {
    const initial = createOperationsState([operation('running', 'copy')]);
    const paused = reduceOperationEvents(initial, [
      event(1, {
        type: 'operation.progress',
        operationId: 'copy',
        progress: { completedItems: 3, completedBytes: 1_536 },
      }),
      event(2, { type: 'operation.stateChanged', operationId: 'copy', state: 'paused' }),
    ]);
    const resumed = reduceOperationEvents(paused, [
      event(3, { type: 'operation.stateChanged', operationId: 'copy', state: 'running' }),
    ]);

    expect(resumed.byId.copy).toMatchObject({
      state: 'running',
      progress: {
        completedItems: 3,
        totalItems: 4,
        completedBytes: 1_536,
        totalBytes: 2_048,
      },
    });
  });

  it('applies an immediate local state transition without changing progress', () => {
    const initial = createOperationsState([operation('running', 'copy')]);

    const cancelling = transitionOperationState(initial, 'copy', 'cancelling');

    expect(cancelling.byId.copy).toMatchObject({
      state: 'cancelling',
      progress: initial.byId.copy?.progress,
    });
  });
});

describe('OperationCentre states', () => {
  let root: HTMLElement;

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
  });

  afterEach(() => {
    m.mount(root, null);
    root.remove();
  });

  it('offers an accessible close control without affecting operation actions', () => {
    const onClose = vi.fn();

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
          onClose,
        }),
    });

    const close = root.querySelector<HTMLButtonElement>('.fm-operation-centre-close');
    expect(close?.getAttribute('aria-label')).toBe('Hide Operations Centre');
    close?.click();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('shows queued, running, paused, completed, and failed states with appropriate controls', () => {
    const operations = [
      operation('queued'),
      operation('running'),
      operation('paused'),
      { ...operation('completed'), result: { message: 'Copied 4 items.' } },
      operation('failed'),
    ];
    const onCancel = vi.fn();
    const onPause = vi.fn();
    const onResume = vi.fn();
    const onDismiss = vi.fn();

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: {
            ...createOperationsState(operations),
            failuresById: {
              failed: {
                code: 'permissionDenied',
                message: 'Could not copy report.pdf.',
                details: { reason: 'Permission denied' },
              },
            },
          },
          onCancel,
          onPause,
          onResume,
          onDismiss,
        }),
    });

    expect(root.querySelectorAll('.fm-operation')).toHaveLength(5);
    expect(root.textContent).toContain('report.pdf');
    expect(root.textContent).toContain('512 B/s');
    expect(root.querySelector('[data-operation-id="completed"] .fm-operation-result')).toBeNull();
    expect(root.textContent).toContain('Permission denied.');
    expect(root.querySelector('details')?.textContent).toContain('Permission denied');
    expect(
      root.querySelector('[data-operation-id="queued"] [data-action="cancel"]'),
    ).not.toBeNull();
    expect(
      root.querySelector('[data-operation-id="running"] [data-action="pause"]'),
    ).not.toBeNull();
    expect(
      root.querySelector('[data-operation-id="paused"] [data-action="resume"]'),
    ).not.toBeNull();
    expect(
      root.querySelector('[data-operation-id="completed"] [data-action="dismiss"]'),
    ).not.toBeNull();
    expect(
      root.querySelector('[data-operation-id="failed"] [data-action="dismiss"]'),
    ).not.toBeNull();
  });

  it('shows a running transfer ETA beside its controls', () => {
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([operation('running')]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const controls = root.querySelector('[data-operation-id="running"] .fm-operation-controls');
    expect(controls?.querySelector('.fm-operation-eta')?.textContent).toBe('ETA 0:02');
    expect(controls?.lastElementChild?.classList).toContain('fm-operation-eta');
  });

  it('does not extrapolate a delete ETA from fluctuating byte rates', () => {
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([{ ...operation('running'), kind: 'delete' }]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(root.querySelector('.fm-operation-eta')).toBeNull();
    expect(root.querySelector('.fm-operation')?.textContent).toContain('2 / 4 items');
  });

  const runningWithoutRate = operation('running');
  delete runningWithoutRate.progress.bytesPerSecond;

  it.each([
    ['paused transfer', operation('paused')],
    ['transfer without a measured rate', runningWithoutRate],
  ])('does not estimate completion for a %s', (_description, transfer) => {
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([transfer]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(root.querySelector('.fm-operation-eta')).toBeNull();
  });

  it('announces failures with retained transfer context and a recovery path', () => {
    const failed: Operation = {
      ...operation('failed'),
      sources: [
        {
          id: 'report',
          location: {
            providerId: 'local',
            uri: 'file:///Documents/The%20Report%20%282026%29.pdf',
          },
        },
      ],
      destination: {
        providerId: 'sftp',
        uri: 'sftp://server/home/demo/The%20Report%20%282026%29.pdf',
      },
    };
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: {
            ...createOperationsState([failed]),
            failuresById: {
              failed: {
                code: 'permissionDenied',
                message: 'Could not copy report.pdf.',
                details: { reason: 'Permission denied' },
              },
            },
          },
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const failure = root.querySelector('[data-operation-id="failed"] .fm-operation-failure');
    // The app-level live region announces it (task 0530).
    expect(failure?.getAttribute('role')).toBeNull();
    expect(failure?.textContent).toContain('Permission denied.');
    expect(failure?.textContent).toContain('file:///Documents/The Report (2026).pdf');
    expect(failure?.textContent).toContain('sftp://server/home/demo/The Report (2026).pdf');
    expect(failure?.textContent).not.toContain('%20');
    expect(failure?.textContent).not.toContain('%28');
    expect(failure?.textContent).toContain(
      'Procyon cannot write to the destination. Choose a writable folder or update its permissions.',
    );
  });

  it.each([
    [
      'insufficientSpace',
      'The destination does not have enough available space. Free space or choose another destination.',
    ],
    ['operationFailed', 'Review the error above, then run the operation again.'],
  ])('shows recovery guidance for %s failures', (code, recovery) => {
    const failed = operation('failed');
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: {
            ...createOperationsState([failed]),
            failuresById: {
              failed: {
                code,
                message: 'Could not copy report.pdf.',
              },
            },
          },
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(
      root.querySelector('[data-operation-id="failed"] .fm-operation-failure-recovery')
        ?.textContent,
    ).toBe(recovery);
  });

  it('makes partial results explicit for a cancelled operation', () => {
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([operation('cancelled')]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const result = root.querySelector('[data-operation-id="cancelled"] .fm-operation-result');
    expect(result?.textContent).toBe('Cancelled after 2 / 4 items (1 K / 2 K).');
  });

  it('uses a status icon and compact totals for completed operations', () => {
    const completed: Operation = {
      ...operation('completed'),
      progress: {
        ...operation('completed').progress,
        completedItems: 21,
        totalItems: 21,
        completedBytes: 36_400_000,
        totalBytes: 36_400_000,
      },
    };
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([completed]),
          formatSettings: { sizeFormat: 'decimal', dateFormat: 'medium', locale: 'en-US' },
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const summary = root.querySelector('.fm-operation-summary');
    expect(summary?.textContent).toContain('Copy✓');
    expect(summary?.textContent).toContain('21 items');
    expect(summary?.textContent).toContain('36.4 M');
    expect(summary?.textContent).not.toContain('Completed');
    expect(summary?.textContent).not.toContain('21 / 21');
    expect(summary?.querySelector('.fm-operation-state')?.getAttribute('aria-label')).toBe(
      'Completed',
    );
  });

  it('uses the singular item label for a one-item operation', () => {
    const completed: Operation = {
      ...operation('completed'),
      progress: {
        ...operation('completed').progress,
        completedItems: 1,
        totalItems: 1,
      },
    };
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([completed]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(root.querySelector('.fm-operation-summary')?.textContent).toContain('1 item');
    expect(root.querySelector('.fm-operation-summary')?.textContent).not.toContain('1 items');
  });

  it('renders an empty state when there are no operations', () => {
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(root.querySelector('.fm-operation-centre')).not.toBeNull();
    expect(root.textContent).toContain('No operations to show.');
    expect(
      root.querySelector<HTMLButtonElement>('.fm-operation-centre-show-all')?.textContent,
    ).toBe('Show all');
    expect(root.querySelector<HTMLButtonElement>('.fm-operation-centre-show-all')?.disabled).toBe(
      true,
    );
  });

  it('shows the most recent operation first', () => {
    const older = { ...operation('running', 'older'), createdAt: '2026-07-31T10:00:00Z' };
    const newer = { ...operation('running', 'newer'), createdAt: '2026-07-31T10:01:00Z' };

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([older, newer]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(
      [...root.querySelectorAll<HTMLElement>('.fm-operation')].map(
        (element) => element.dataset.operationId,
      ),
    ).toEqual(['newer', 'older']);
  });

  it('restores dismissed history through Show all', () => {
    const onShowAll = vi.fn();
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
          hasDismissedOperations: true,
          onShowAll,
        }),
    });

    root.querySelector<HTMLButtonElement>('.fm-operation-centre-show-all')?.click();
    expect(onShowAll).toHaveBeenCalledOnce();
  });

  it('dismisses every visible operation through Dismiss all', () => {
    const onDismiss = vi.fn();
    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([
            operation('completed', 'first'),
            operation('failed', 'second'),
          ]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss,
        }),
    });

    const dismissAll = root.querySelector<HTMLButtonElement>('.fm-operation-centre-show-all');
    expect(dismissAll?.textContent).toBe('Dismiss all');
    dismissAll?.click();
    expect(onDismiss.mock.calls).toEqual([['first'], ['second']]);
  });

  it('shows a match count instead of the current-entry filename for a running search', () => {
    const search: Operation = {
      ...operation('running', 'search'),
      kind: 'search',
      progress: {
        ...operation('running').progress,
        completedItems: 15,
      },
    };

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([search]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const summary = root.querySelector('[data-operation-id="search"] .fm-operation-summary');
    expect(summary?.textContent).toContain('15 files found');
    // Neither the scanned-entry filename nor the generic "items"/bytes readout should show.
    expect(summary?.textContent).not.toContain('report.pdf');
    expect(summary?.textContent).not.toContain('items');
    expect(summary?.textContent).not.toContain('B');
  });

  it('reports a cancelled search in files, not bytes', () => {
    const search: Operation = { ...operation('cancelled', 'search'), kind: 'search' };

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([search]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const result = root.querySelector('[data-operation-id="search"] .fm-operation-result');
    expect(result?.textContent).toBe('Cancelled after finding 2 / 4 files.');
  });

  it('shows entry-level warning details for completedWithWarnings operations', () => {
    const withWarnings: Operation = {
      ...operation('completedWithWarnings', 'warned-copy'),
      errors: [
        {
          entry: {
            id: 'existing-folder',
            location: { providerId: 'sftp', uri: 'sftp://server/home/demo/existing-folder' },
          },
          message: 'Skipped because destination already exists.',
        },
      ],
    };

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([withWarnings]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    expect(root.querySelector('[data-operation-id="warned-copy"] .fm-operation-result')).toBeNull();
    const warningText = root.querySelector(
      '[data-operation-id="warned-copy"] .fm-operation-warning',
    );
    expect(warningText?.textContent).toContain(
      'existing-folder: Skipped because destination already exists.',
    );
  });

  it('localises coded entry-level warnings and falls back to English for unknown codes', () => {
    setLocale('nl');
    const entry = {
      id: 'existing-folder',
      location: { providerId: 'local', uri: 'file:///home/demo/existing-folder' },
    };
    const withWarnings: Operation = {
      ...operation('completedWithWarnings', 'coded-copy'),
      errors: [
        { entry, message: 'Permission denied.', code: 'permissionDenied' },
        { entry, message: 'Brand new failure.', code: 'notYetTranslated' },
      ],
    };

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([withWarnings]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onDismiss: vi.fn(),
        }),
    });

    const text = root.querySelector(
      '[data-operation-id="coded-copy"] .fm-operation-warning',
    )?.textContent;
    expect(text).toContain('existing-folder: Toegang geweigerd.');
    expect(text).toContain('existing-folder: Brand new failure.');
    setLocale('en');
  });

  it('offers undo only when history marks it safe and explains unavailable entries', () => {
    const onUndo = vi.fn();
    const undoable: Operation = {
      ...operation('completed', 'undoable'),
      sources: [
        {
          id: 'report',
          location: { providerId: 'local', uri: 'file:///Documents/report.pdf' },
        },
        {
          id: 'notes',
          location: { providerId: 'local', uri: 'file:///Documents/notes.txt' },
        },
      ],
      completedAt: '2026-08-31T15:00:02Z',
      undo: { available: true },
    };
    const irreversible: Operation = {
      ...operation('completed', 'irreversible'),
      undo: { available: false, reason: 'Permanent delete cannot be undone.' },
    };

    m.mount(root, {
      view: () =>
        m(OperationCentre, {
          state: createOperationsState([undoable, irreversible]),
          onCancel: vi.fn(),
          onPause: vi.fn(),
          onResume: vi.fn(),
          onUndo,
          onDismiss: vi.fn(),
        }),
    });

    root
      .querySelector<HTMLButtonElement>('[data-operation-id="undoable"] [data-action="undo"]')
      ?.click();
    expect(onUndo).toHaveBeenCalledWith('undoable');
    expect(
      root.querySelector('[data-operation-id="undoable"] [data-action="dismiss"]'),
    ).not.toBeNull();
    expect(
      root.querySelector<HTMLTimeElement>('[data-operation-id="undoable"] time')?.dateTime,
    ).toBe('2026-08-31T15:00:02Z');
    const sources = root.querySelector('[data-operation-id="undoable"] .fm-operation-sources');
    expect(sources?.tagName).toBe('DETAILS');
    expect(sources?.hasAttribute('open')).toBe(false);
    expect(sources?.querySelector('.fm-operation-source-preview')?.textContent).toBe(
      'report.pdf, notes.txt',
    );
    expect(sources?.querySelector('summary')?.getAttribute('aria-label')).toBe(
      'Show or hide file list',
    );
    expect([...(sources?.querySelectorAll('li') ?? [])].map((item) => item.textContent)).toEqual([
      'report.pdf',
      'notes.txt',
    ]);
    expect(root.querySelector('[data-operation-id="undoable"] progress')).toBeNull();
    expect(root.querySelector('[data-operation-id="undoable"] .fm-operation-result')).toBeNull();
    expect(
      root.querySelector('[data-operation-id="irreversible"] [data-action="undo"]'),
    ).toHaveProperty('disabled', true);
    expect(
      root.querySelector('[data-operation-id="irreversible"] [data-action="dismiss"]'),
    ).not.toBeNull();
    expect(
      root
        .querySelector('[data-operation-id="irreversible"] [data-action="undo"]')
        ?.getAttribute('title'),
    ).toBe('Permanent delete cannot be undone.');
    expect(
      [
        ...root.querySelectorAll<HTMLButtonElement>(
          '[data-operation-id="undoable"] .fm-operation-controls button',
        ),
      ].map((control) => control.textContent),
    ).toEqual(['Dismiss', 'Undo']);
    expect(
      [
        ...root.querySelectorAll<HTMLButtonElement>(
          '[data-operation-id="irreversible"] .fm-operation-controls button',
        ),
      ].map((control) => control.textContent),
    ).toEqual(['Dismiss', 'Undo']);
  });
});
