/**
 * Turns operation state changes into screen-reader announcements (task 0530): start (once),
 * completion, failure and "decision needed", at most one per operation every two seconds.
 */
import type { AnnounceOptions } from '../../components/live-announcer';
import { operationFailureText, t } from '../../i18n';
import type { Operation, OperationId, OperationState } from '../../models';
import { operationKindLabel } from './operation-centre';
import type { OperationCentreState } from './operation-state';

const PER_OPERATION_INTERVAL_MS = 2_000;

type Phase = 'started' | 'decision' | 'completed' | 'warnings' | 'failed';

interface Tracked {
  phase: Phase;
  started: boolean;
  lastSpoken: number;
  pending?: { readonly text: string; readonly options: AnnounceOptions | undefined } | undefined;
  timer?: ReturnType<typeof setTimeout> | undefined;
}

function phaseOf(state: OperationState): Phase | undefined {
  switch (state) {
    case 'queued':
    case 'planning':
    case 'running':
      return 'started';
    case 'waitingForConflictResolution':
      return 'decision';
    case 'completed':
      return 'completed';
    case 'completedWithWarnings':
      return 'warnings';
    case 'failed':
      return 'failed';
    default:
      return undefined;
  }
}

function sentence(phase: Phase, operation: Operation, next: OperationCentreState): string {
  const kind = operationKindLabel(operation.kind);
  switch (phase) {
    case 'started':
      return t('a11y', 'operationStarted', { kind });
    case 'decision':
      return t('a11y', 'operationDecision', { kind });
    case 'completed':
      return t('a11y', 'operationCompleted', { kind });
    case 'warnings':
      return t('a11y', 'operationWarnings', { kind });
    case 'failed': {
      const failure = next.failuresById[operation.id];
      const text = t('a11y', 'operationFailed', { kind });
      return failure === undefined ? text : `${text}: ${operationFailureText(failure)}`;
    }
  }
}

export function createOperationAnnouncer(say: (text: string, options?: AnnounceOptions) => void): {
  observe(
    ids: Iterable<OperationId>,
    previous: OperationCentreState,
    next: OperationCentreState,
  ): void;
} {
  const tracked = new Map<OperationId, Tracked>();

  function speak(entry: Tracked): void {
    const { pending } = entry;
    entry.pending = undefined;
    entry.timer = undefined;
    if (pending === undefined) return;
    entry.lastSpoken = Date.now();
    say(pending.text, pending.options);
  }

  function observeOne(
    id: OperationId,
    previous: OperationCentreState,
    next: OperationCentreState,
  ): void {
    const operation = next.byId[id];
    if (operation === undefined) return;
    const phase = phaseOf(operation.state);
    if (phase === undefined) return;
    let entry = tracked.get(id);
    if (entry === undefined) {
      // Replayed history of an operation that had already ended is not news.
      if (phase !== 'started' && previous.byId[id]?.state === operation.state) return;
      entry = { phase, started: false, lastSpoken: Number.NEGATIVE_INFINITY };
      tracked.set(id, entry);
    } else if (entry.phase === phase) {
      return;
    }
    entry.phase = phase;
    if (phase === 'started') {
      if (entry.started) return;
    }
    entry.started = true;
    entry.pending = {
      text: sentence(phase, operation, next),
      options: phase === 'failed' ? { assertive: true } : undefined,
    };
    if (entry.timer !== undefined) return;
    const wait = entry.lastSpoken + PER_OPERATION_INTERVAL_MS - Date.now();
    if (wait <= 0) speak(entry);
    else {
      const waiting = entry;
      entry.timer = setTimeout(() => speak(waiting), wait);
    }
  }

  return {
    observe(ids, previous, next) {
      for (const id of new Set(ids)) observeOne(id, previous, next);
    },
  };
}
