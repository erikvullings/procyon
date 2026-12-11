import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { EntrySummary, PaneId } from '../../models';

/** Selections fetching more than this ask first, then show progress (task 0164, phase 2). */
export const DOWNLOAD_CONFIRM_THRESHOLD_BYTES = 100 * 1024 ** 2;

/** The files among `entries` that are cloud placeholders, in selection order. */
export function placeholdersIn(entries: readonly EntrySummary[]): readonly EntrySummary[] {
  return entries.filter(
    (entry) =>
      entry.kind === 'file' &&
      (entry.availability === 'onlineOnly' || entry.availability === 'downloading'),
  );
}

/** Whether downloading `totalBytes` should be confirmed first. */
export function needsDownloadConfirmation(totalBytes: number): boolean {
  return totalBytes > DOWNLOAD_CONFIRM_THRESHOLD_BYTES;
}

export interface DownloadRunOptions {
  /** Stops the run: no further file starts, and an in-flight request is aborted where supported. */
  readonly signal?: AbortSignal;
  /** Called after each file finishes, with the count completed so far. */
  readonly onProgress?: (completed: number) => void;
}

/**
 * Downloads placeholders one at a time, stopping at the first failure so the user sees which
 * item broke rather than a burst of errors. A cancelled run stops between files and resolves
 * normally; an aborted request rejects with the abort error.
 */
export async function downloadPlaceholders(
  client: Pick<WorkspaceClient, 'downloadEntry'>,
  placeholders: readonly EntrySummary[],
  options: DownloadRunOptions = {},
): Promise<void> {
  let completed = 0;
  for (const entry of placeholders) {
    if (options.signal?.aborted) return;
    await client.downloadEntry(entry.location, options.signal);
    completed += 1;
    options.onProgress?.(completed);
  }
}

/**
 * Downloads `placeholders`, then reloads `paneId` so the availability badges follow, even when a
 * download failed or was cancelled part-way.
 */
export async function downloadAndReload(
  client: Pick<WorkspaceClient, 'downloadEntry'>,
  navigation: { load(paneId: PaneId): Promise<unknown> },
  paneId: PaneId | undefined,
  placeholders: readonly EntrySummary[],
  options: DownloadRunOptions = {},
): Promise<void> {
  try {
    await downloadPlaceholders(client, placeholders, options);
  } finally {
    if (paneId !== undefined) await navigation.load(paneId);
  }
}
