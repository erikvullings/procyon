/** Waits before each re-check of a capability that was unavailable when the app started. */
export const AVAILABILITY_RETRY_DELAYS_MS: readonly number[] = [
  3_000, 8_000, 15_000, 30_000, 60_000,
];

/**
 * Re-runs `check` until it reports the capability available, at the given delays.
 *
 * The semantic worker, its model and the indexed library come up some seconds after the window
 * does, so the first answer at startup can be "not available" for a capability that is simply not
 * ready yet. Without a re-check the command stays disabled until something unrelated refreshes it.
 * Returns a function that cancels the pending re-checks.
 */
export function recheckUntilAvailable(
  check: () => Promise<boolean>,
  delaysMs: readonly number[] = AVAILABILITY_RETRY_DELAYS_MS,
  schedule: (run: () => void, delayMs: number) => () => void = (run, delayMs) => {
    const handle = setTimeout(run, delayMs);
    return () => clearTimeout(handle);
  },
): () => void {
  let cancelled = false;
  let cancelPending: (() => void) | undefined;
  const step = (index: number): void => {
    const delay = delaysMs[index];
    if (delay === undefined || cancelled) return;
    cancelPending = schedule(() => {
      if (cancelled) return;
      void check().then(
        (available) => {
          if (!available) step(index + 1);
        },
        () => step(index + 1),
      );
    }, delay);
  };
  step(0);
  return () => {
    cancelled = true;
    cancelPending?.();
  };
}
