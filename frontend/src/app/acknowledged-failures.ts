/**
 * Remembers which failed semantic indexing jobs the user has already seen, so the same failure
 * is not announced again in the activity list on every start. Semantic settings still lists it.
 *
 * A failure counts as seen for as many failed sources as the user acknowledged: when a later
 * run fails on *more* sources, the warning comes back.
 */
const STORAGE_KEY = 'fm.acknowledgedSemanticFailures';

type Acknowledged = Record<string, number>;

function read(storage: Pick<Storage, 'getItem'>): Acknowledged {
  try {
    const parsed: unknown = JSON.parse(storage.getItem(STORAGE_KEY) ?? '{}');
    return typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)
      ? (parsed as Acknowledged)
      : {};
  } catch {
    return {};
  }
}

/** Records that `jobId`'s failure, with `errors` failed sources, was seen. */
export function acknowledgeFailure(
  storage: Pick<Storage, 'getItem' | 'setItem'>,
  jobId: string,
  errors: number,
): void {
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify({ ...read(storage), [jobId]: errors }));
  } catch {
    // Storage full or unavailable: the warning just reappears next start.
  }
}

/** `true` when a failure of `jobId` with `errors` failed sources was already seen. */
export function isFailureAcknowledged(
  storage: Pick<Storage, 'getItem'>,
  jobId: string,
  errors: number,
): boolean {
  const seen = read(storage)[jobId];
  return seen !== undefined && errors > 0 && errors <= seen;
}
