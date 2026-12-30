import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import type { LabellingJob } from '../../models';
import { createLabellingJobs } from './labelling-jobs';

const job = (patch: Partial<LabellingJob>): LabellingJob => ({
  vocabularyId: 'topics',
  name: 'Topics',
  running: true,
  done: 2,
  total: 5,
  cancelled: false,
  published: 0,
  ...patch,
});

describe('labelling jobs', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('polls while a job runs and stops once it is done', async () => {
    const getLabellingJobs = vi
      .fn()
      .mockResolvedValueOnce({ jobs: [job({})] })
      .mockResolvedValue({ jobs: [job({ running: false, published: 1 })] });
    const jobs = createLabellingJobs(
      () => ({ getLabellingJobs }) as unknown as SemanticClient,
      () => {},
    );
    const listener = vi.fn();
    jobs.subscribe(listener);

    await jobs.refresh();
    expect(jobs.cards()).toMatchObject([{ id: 'labelling:topics', finished: false }]);

    await vi.advanceTimersByTimeAsync(10_000);
    expect(getLabellingJobs).toHaveBeenCalledTimes(2);
    expect(jobs.jobOf('topics')?.published).toBe(1);
    expect(listener).toHaveBeenCalledTimes(2);
    expect(jobs.cards()).toEqual([]);
  });

  it('cancels a running job and keeps a failed one until dismissed', async () => {
    const cancelLabellingJob = vi.fn().mockResolvedValue({
      jobs: [job({ running: false, error: 'worker gone' })],
    });
    const getLabellingJobs = vi.fn().mockResolvedValue({ jobs: [job({})] });
    const jobs = createLabellingJobs(
      () => ({ getLabellingJobs, cancelLabellingJob }) as unknown as SemanticClient,
      () => {},
    );
    await jobs.refresh();

    jobs.cards()[0]?.onCancel?.();
    await vi.advanceTimersByTimeAsync(0);
    expect(cancelLabellingJob).toHaveBeenCalledWith({ vocabularyId: 'topics' });
    expect(jobs.cards()).toMatchObject([{ finished: true, detail: 'worker gone' }]);

    jobs.cards()[0]?.onDismiss?.();
    expect(jobs.cards()).toEqual([]);
  });
});
