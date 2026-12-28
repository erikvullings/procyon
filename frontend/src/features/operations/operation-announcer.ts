/**
 * Turns operation state changes into screen-reader announcements (task 0530): start (once),
 * completion, failure and "decision needed", at most one per operation every two seconds. An
 * operation is forgotten once its outcome has been said.
 */
import type { AnnounceOptions } from '../../components/live-announcer';
import { operationFailureText, t } from '../../i18n';
import type { Operation, OperationId, OperationState } from '../../models';
import { operationKindLabel } from './operation-centre';
import type { OperationCentreState } from './operation-state';

const PER_OPERATION_INTERVAL_MS = 2_000;
/** A failed state arrives before its reason; how long to wait for that. */
const FAILURE_REASON_GRACE_MS = 250;
/** How many finished operations are remembered so that a replay is not announced again. */
const MAX_FINISHED = 200;

type Phase = 'started' | 'decision' | 'completed' | 'warnings' | 'failed';

interface Tracked {
  phase: Phase;
  started: boolean;
  lastSpoken: number;
  pending?: { readonly phase: Phase; readonly text: string } | undefined;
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

function isOutcome(phase: Phase): boolean {
  return phase === 'completed' || phase === 'warnings' || phase === 'failed';
}

function optionsFor(phase: Phase): AnnounceOptions | undefined {
  if (phase === 'failed') return { assertive: true };
  return phase === 'decision' ? { priority: true } : undefined;
}

function cancelPending(entry: Tracked): void {
  if (entry.timer !== undefined) clearTimeout(entry.timer);
  entry.timer = undefined;
  entry.pending = undefined;
}

export function createOperationAnnouncer(say: (text: string, options?: AnnounceOptions) => void): {
  observe(
    ids: Iterable<OperationId>,
    previous: OperationCentreState,
    next: OperationCentreState,
  ): void;
  /** Operations still being followed; for tests. */
  trackedCount(): number;
} {
  const tracked = new Map<OperationId, Tracked>();
  const finished = new Set<OperationId>();

  function forget(id: OperationId): void {
    const entry = tracked.get(id);
    if (entry !== undefined) cancelPending(entry);
    tracked.delete(id);
    finished.add(id);
    const oldest = finished.values().next().value;
    if (finished.size > MAX_FINISHED && oldest !== undefined) finished.delete(oldest);
  }

  function speak(id: OperationId, entry: Tracked): void {
    const { pending } = entry;
    entry.pending = undefined;
    entry.timer = undefined;
    if (pending === undefined) return;
    entry.lastSpoken = Date.now();
    say(pending.text, optionsFor(pending.phase));
    if (isOutcome(pending.phase)) forget(id);
  }

  /** No longer waiting for the person: a request that was not said yet is out of date. */
  function leaveDecision(entry: Tracked): void {
    if (entry.phase !== 'decision') return;
    entry.phase = 'started';
    if (entry.pending?.phase === 'decision') cancelPending(entry);
  }

  function observeOne(
    id: OperationId,
    previous: OperationCentreState,
    next: OperationCentreState,
  ): void {
    const operation = next.byId[id];
    if (operation === undefined) return;
    const phase = phaseOf(operation.state);
    let entry = tracked.get(id);
    if (entry !== undefined && phase !== 'decision') leaveDecision(entry);
    if (operation.state === 'cancelled') {
      forget(id);
      return;
    }
    if (phase === undefined) return;
    if (finished.has(id)) {
      if (isOutcome(phase)) return;
      // Running again (a retry): its start was said before.
      finished.delete(id);
      entry = { phase: 'started', started: true, lastSpoken: Number.NEGATIVE_INFINITY };
      tracked.set(id, entry);
    }
    if (entry === undefined) {
      // Replayed history of an operation that had already ended is not news.
      if (phase !== 'started' && previous.byId[id]?.state === operation.state) return;
      entry = { phase, started: false, lastSpoken: Number.NEGATIVE_INFINITY };
      tracked.set(id, entry);
    } else if (entry.phase === phase) {
      if (phase === 'failed' && entry.pending !== undefined) {
        entry.pending = { phase, text: sentence(phase, operation, next) };
      }
      return;
    }
    entry.phase = phase;
    if (phase === 'started' && entry.started) return;
    entry.started = true;
    entry.pending = { phase, text: sentence(phase, operation, next) };
    if (entry.timer !== undefined) return;
    const grace =
      phase === 'failed' && next.failuresById[id] === undefined ? FAILURE_REASON_GRACE_MS : 0;
    const wait = Math.max(grace, entry.lastSpoken + PER_OPERATION_INTERVAL_MS - Date.now());
    if (wait <= 0) speak(id, entry);
    else {
      const waiting = entry;
      entry.timer = setTimeout(() => speak(id, waiting), wait);
    }
  }

  return {
    observe(ids, previous, next) {
      for (const id of new Set(ids)) observeOne(id, previous, next);
    },
    trackedCount: () => tracked.size,
  };
}
