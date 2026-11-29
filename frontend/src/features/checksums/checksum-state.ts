import type {
  ChecksumAlgorithm,
  ChecksumEntry,
  DuplicateFile,
  DuplicateGroup,
  DuplicateScanProgress,
  Location,
  VerificationReport,
} from '../../models';

/** Live state for the checksum results panel (spec §18, task 0077). */
export interface ChecksumState {
  readonly jobId?: string;
  readonly algorithms: readonly ChecksumAlgorithm[];
  readonly entries: readonly ChecksumEntry[];
  readonly totalEntries: number;
  readonly isComplete: boolean;
  readonly isCancelled: boolean;
  /** Report from the most recent "verify against checksum file" run. */
  readonly verification?: VerificationReport;
  /** Where the results were most recently written, for a "saved to …" hint. */
  readonly savedTo?: Location;
  readonly error?: string;
}

/** Live state for the duplicate-review panel. */
export interface DuplicateState {
  readonly scanId?: string;
  readonly roots: readonly Location[];
  readonly groups: readonly DuplicateGroup[];
  readonly isComplete: boolean;
  readonly isCancelled: boolean;
  readonly warningsCount: number;
  /** URIs the user has ticked for deletion. */
  readonly selectedUris: ReadonlySet<string>;
  readonly error?: string;
  /** Where a running scan has got to; absent once it finishes. */
  readonly progress?: DuplicateScanProgress;
}

export function initialChecksumState(): ChecksumState {
  return {
    algorithms: [],
    entries: [],
    totalEntries: 0,
    isComplete: false,
    isCancelled: false,
  };
}

export function initialDuplicateState(): DuplicateState {
  return {
    roots: [],
    groups: [],
    isComplete: false,
    isCancelled: false,
    warningsCount: 0,
    selectedUris: new Set(),
  };
}

/** Replaces any previous job with a freshly started one. */
export function withChecksumJobStarted(
  jobId: string,
  algorithms: readonly ChecksumAlgorithm[],
  totalEntries: number,
): ChecksumState {
  return {
    jobId,
    algorithms,
    entries: [],
    totalEntries,
    isComplete: false,
    isCancelled: false,
  };
}

/**
 * Appends the next page of a job's results, read from the paged API. A no-op
 * for a job that is not the tracked one (a stale poll landing after a restart).
 */
export function withChecksumBatch(
  state: ChecksumState,
  jobId: string,
  entries: readonly ChecksumEntry[],
  isComplete: boolean,
  isCancelled: boolean,
): ChecksumState {
  if (state.jobId !== jobId || state.isComplete) return state;
  return { ...state, entries: [...state.entries, ...entries], isComplete, isCancelled };
}

export function withChecksumCleared(): ChecksumState {
  return initialChecksumState();
}

export function withChecksumError(state: ChecksumState, message: string): ChecksumState {
  return { ...state, error: message };
}

/** Records a successful save and clears any stale error. */
export function withChecksumSaved(state: ChecksumState, location: Location): ChecksumState {
  const { error: _cleared, ...rest } = state;
  return { ...rest, savedTo: location };
}

export function withVerificationReport(
  state: ChecksumState,
  report: VerificationReport,
): ChecksumState {
  if (state.jobId !== report.jobId) return state;
  return { ...state, verification: report };
}

export function withDuplicateScanStarted(
  scanId: string,
  roots: readonly Location[],
): DuplicateState {
  return {
    scanId,
    roots,
    groups: [],
    isComplete: false,
    isCancelled: false,
    warningsCount: 0,
    selectedUris: new Set(),
  };
}

/** Applies the terminal `duplicates.resultsReady` event to the tracked scan. */
/** Records a running scan's position; ignored for a scan that is not tracked or has finished. */
export function withDuplicateProgress(
  state: DuplicateState,
  scanId: string,
  progress: DuplicateScanProgress,
): DuplicateState {
  if (state.scanId !== scanId || state.isComplete) return state;
  return { ...state, progress };
}

export function withDuplicateResults(
  state: DuplicateState,
  scanId: string,
  groups: readonly DuplicateGroup[],
  isCancelled: boolean,
  warningsCount: number,
): DuplicateState {
  if (state.scanId !== scanId) return state;
  return { ...state, groups, isComplete: true, isCancelled, warningsCount };
}

export function withDuplicateCleared(): DuplicateState {
  return initialDuplicateState();
}

export function withDuplicateError(state: DuplicateState, message: string): DuplicateState {
  return { ...state, error: message };
}

/** Toggles one path's "delete this copy" tick. */
export function withDuplicateSelectionToggled(state: DuplicateState, uri: string): DuplicateState {
  const next = new Set(state.selectedUris);
  if (next.has(uri)) next.delete(uri);
  else next.add(uri);
  return { ...state, selectedUris: next };
}

export function withDuplicateSelectionCleared(state: DuplicateState): DuplicateState {
  return { ...state, selectedUris: new Set() };
}

/** Which copy a bulk selection keeps; the others are ticked for deletion. */
export type DuplicateKeepRule = 'newest' | 'oldest';

/**
 * Ticks every distinct copy in each group except the one `rule` keeps. Copies
 * without a modification time never win over dated ones; ties keep the first
 * copy listed. Hardlink clusters are never ticked: they are one file.
 */
export function duplicateSelectionKeeping(
  groups: readonly DuplicateGroup[],
  rule: DuplicateKeepRule,
): ReadonlySet<string> {
  const selected = new Set<string>();
  for (const group of groups) {
    const files: readonly DuplicateFile[] =
      group.distinctFiles ?? group.distinctLocations.map((location) => ({ location }));
    if (files.length < 2) continue;
    const dated = files.filter((file) => file.modifiedAt !== undefined);
    let keeper = files[0];
    if (dated.length > 0) {
      keeper = dated.reduce((best, file) => {
        const time = Date.parse(file.modifiedAt ?? '');
        const bestTime = Date.parse(best.modifiedAt ?? '');
        return rule === 'newest' ? (time > bestTime ? file : best) : time < bestTime ? file : best;
      });
    }
    for (const file of files) {
      if (file !== keeper) selected.add(file.location.uri);
    }
  }
  return selected;
}

export function withDuplicateSelection(
  state: DuplicateState,
  uris: ReadonlySet<string>,
): DuplicateState {
  return { ...state, selectedUris: new Set(uris) };
}

/** Total bytes a completed scan says could be reclaimed. */
export function totalReclaimableBytes(state: DuplicateState): number {
  return state.groups.reduce((total, group) => total + group.reclaimableBytes, 0);
}

/**
 * Every location the user has ticked, as a flat list ready for the normal
 * delete flow.
 */
export function selectedLocations(state: DuplicateState): readonly Location[] {
  const byUri = new Map<string, Location>();
  for (const group of state.groups) {
    for (const location of group.distinctLocations) byUri.set(location.uri, location);
    for (const cluster of group.hardlinkClusters) {
      for (const location of cluster.locations) byUri.set(location.uri, location);
    }
  }
  return [...state.selectedUris]
    .map((uri) => byUri.get(uri))
    .filter((location): location is Location => location !== undefined);
}

/**
 * Whether ticking `uri` would leave its group with no copy at all.
 *
 * Duplicate review must never let the user delete every copy of a piece of
 * content by accident, so the UI keeps at least one path per group untickable
 * once the rest are ticked. Hardlink clusters count as a single copy, since
 * deleting one of their paths reclaims nothing and leaves the content intact.
 */
export function wouldDeleteEveryCopy(state: DuplicateState, uri: string): boolean {
  const group = state.groups.find(
    (candidate) =>
      candidate.distinctLocations.some((location) => location.uri === uri) ||
      candidate.hardlinkClusters.some((cluster) =>
        cluster.locations.some((location) => location.uri === uri),
      ),
  );
  if (group === undefined) return false;
  if (state.selectedUris.has(uri)) return false;

  const distinctSurviving = group.distinctLocations.filter(
    (location) => location.uri !== uri && !state.selectedUris.has(location.uri),
  ).length;
  const clustersSurviving = group.hardlinkClusters.filter((cluster) =>
    cluster.locations.some(
      (location) => location.uri !== uri && !state.selectedUris.has(location.uri),
    ),
  ).length;
  return distinctSurviving + clustersSurviving === 0;
}

/** One file whose computed digest equals a value the user pasted. */
export interface DigestMatch {
  readonly relativePath: string;
  readonly algorithm: ChecksumAlgorithm;
}

/**
 * Finds the files whose digest equals `pasted`, trying every computed algorithm (a 64-digit
 * value is SHA-256 or BLAKE3, so the width alone cannot pick one). Whitespace and letter case
 * are ignored, as digests are routinely pasted from web pages with either.
 */
export function findDigestMatches(
  entries: readonly ChecksumEntry[],
  algorithms: readonly ChecksumAlgorithm[],
  pasted: string,
): readonly DigestMatch[] {
  // Accept a bare digest or pasted checksum-file text: any hex token of digest
  // length counts, so `# sha256` headers and `<digest>  <name>` lines both work.
  const wanted = new Set(
    pasted
      .split(/\s+/)
      .map((token) => token.toLowerCase())
      .filter((token) => /^[0-9a-f]{4,}$/.test(token)),
  );
  if (wanted.size === 0) return [];
  const matches: DigestMatch[] = [];
  for (const entry of entries) {
    if (entry.error != null) continue;
    for (const algorithm of algorithms) {
      const digest = entry.checksums[algorithm]?.toLowerCase();
      if (digest !== undefined && wanted.has(digest)) {
        matches.push({ relativePath: entry.relativePath, algorithm });
      }
    }
  }
  return matches;
}

const AUTO_OPEN_KEY = 'procyon.checksums.autoOpen';

/** Per-viewer preference: open the results modal when a calculation finishes. Defaults to off. */
export function readChecksumAutoOpen(): boolean {
  try {
    return globalThis.localStorage?.getItem(AUTO_OPEN_KEY) === 'true';
  } catch {
    return false;
  }
}

export function writeChecksumAutoOpen(value: boolean): void {
  try {
    globalThis.localStorage?.setItem(AUTO_OPEN_KEY, String(value));
  } catch {
    // Storage can be blocked (private windows); the in-memory choice still applies.
  }
}

/** True when `next` is the moment a running job finishes and auto-open is on. */
export function completesWhileAutoOpen(
  previous: ChecksumState,
  next: ChecksumState,
  autoOpen: boolean,
): boolean {
  return autoOpen && next.jobId !== undefined && next.isComplete && !previous.isComplete;
}
