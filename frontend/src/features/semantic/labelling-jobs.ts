import m from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import type { LabellingJob } from '../../models';
import type { BackgroundJob } from '../operations/operation-centre';

const POLL_MS = 1000;

/** The host's background labelling jobs, read while one of them runs (task 0485). */
export interface LabellingJobs {
  /** Reads the jobs once, then keeps reading while any is running. */
  refresh(): Promise<void>;
  jobOf(vocabularyId: string): LabellingJob | undefined;
  cancel(vocabularyId: string): Promise<void>;
  /** Operation centre cards: running jobs, and failed ones until dismissed. */
  cards(): readonly BackgroundJob[];
  /** Calls `listener` after every read; returns how to stop listening. */
  subscribe(listener: () => void): () => void;
}

export function createLabellingJobs(
  client: () => SemanticClient,
  redraw: () => void = m.redraw,
): LabellingJobs {
  let jobs: readonly LabellingJob[] = [];
  let poll: ReturnType<typeof setTimeout> | undefined;
  const listeners = new Set<() => void>();
  const dismissed = new Set<string>();

  function apply(next: readonly LabellingJob[]): void {
    jobs = next;
    for (const job of jobs) if (job.running) dismissed.delete(job.vocabularyId);
    clearTimeout(poll);
    poll = jobs.some((job) => job.running) ? setTimeout(() => void refresh(), POLL_MS) : undefined;
    for (const listener of listeners) listener();
    redraw();
  }

  async function refresh(): Promise<void> {
    try {
      apply((await client().getLabellingJobs()).jobs);
    } catch {
      // The job runs in the host whether or not it can be read: ask again while one was running.
      if (jobs.some((job) => job.running)) {
        clearTimeout(poll);
        poll = setTimeout(() => void refresh(), POLL_MS);
      }
    }
  }

  async function cancel(vocabularyId: string): Promise<void> {
    apply((await client().cancelLabellingJob({ vocabularyId })).jobs);
  }

  function card(job: LabellingJob): BackgroundJob {
    const failed = !job.running;
    return {
      id: `labelling:${job.vocabularyId}`,
      title: t('themes', 'labellingJob', { name: job.name }),
      detail: failed
        ? (job.error ?? t('themes', 'labellingFailed'))
        : t('themes', 'labellingProgress', { done: job.done, total: job.total }),
      finished: failed,
      ...(failed
        ? {
            onDismiss: () => {
              dismissed.add(job.vocabularyId);
              redraw();
            },
          }
        : { onCancel: () => void cancel(job.vocabularyId) }),
    };
  }

  return {
    refresh,
    cancel,
    jobOf: (vocabularyId) => jobs.find((job) => job.vocabularyId === vocabularyId),
    cards: () =>
      jobs
        .filter((job) => job.running || (job.error != null && !dismissed.has(job.vocabularyId)))
        .map(card),
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}
