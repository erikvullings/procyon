import { describe, expect, it, vi } from 'vitest';
import { recheckUntilAvailable } from './availability-retry';

describe('recheckUntilAvailable', () => {
  const manual = () => {
    const queue: { run: () => void; delay: number }[] = [];
    return {
      queue,
      schedule: (run: () => void, delay: number) => {
        queue.push({ run, delay });
        return () => undefined;
      },
    };
  };

  it('keeps checking at the given delays until the capability is available', async () => {
    const { queue, schedule } = manual();
    const check = vi
      .fn<() => Promise<boolean>>()
      .mockResolvedValueOnce(false)
      .mockRejectedValueOnce(new Error('worker starting'))
      .mockResolvedValueOnce(true);

    recheckUntilAvailable(check, [1, 2, 3, 4], schedule);
    for (let round = 0; round < 3; round += 1) {
      queue.shift()?.run();
      await vi.waitFor(() => expect(check).toHaveBeenCalledTimes(round + 1));
      await Promise.resolve();
    }
    expect(queue).toHaveLength(0);
  });

  it('stops after the last delay and when cancelled', async () => {
    const { queue, schedule } = manual();
    const check = vi.fn<() => Promise<boolean>>().mockResolvedValue(false);
    const cancel = recheckUntilAvailable(check, [1], schedule);
    queue.shift()?.run();
    await vi.waitFor(() => expect(check).toHaveBeenCalledOnce());
    await Promise.resolve();
    expect(queue).toHaveLength(0);

    const second = manual();
    const stop = recheckUntilAvailable(check, [1, 2], second.schedule);
    stop();
    second.queue.shift()?.run();
    await Promise.resolve();
    expect(check).toHaveBeenCalledOnce();
    cancel();
  });
});
