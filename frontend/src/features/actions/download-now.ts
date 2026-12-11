import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { EntrySummary, PaneId } from '../../models';

/** Selections fetching more than this ask first (task 0164, phase 2). */
export const DOWNLOAD_CONFIRM_THRESHOLD_BYTES = 100 * 1024 ** 2;

/** The files among `entries` that are cloud placeholders, in selection order. */
export function placeholdersIn(entries: readonly EntrySummary[]): readonly EntrySummary[] {
  return entries.filter((entry) => entry.kind === 'file' && entry.availability === 'onlineOnly');
}

/** Whether downloading `totalBytes` should be confirmed first. */
export function needsDownloadConfirmation(totalBytes: number): boolean {
  return totalBytes > DOWNLOAD_CONFIRM_THRESHOLD_BYTES;
}

/**
 * Downloads placeholders one at a time, stopping at the first failure so the user sees which
 * item broke rather than a burst of errors.
 */
export async function downloadPlaceholders(
  client: Pick<WorkspaceClient, 'downloadEntry'>,
  placeholders: readonly EntrySummary[],
): Promise<void> {
  for (const entry of placeholders) {
    await client.downloadEntry(entry.location);
  }
}

/**
 * Downloads `placeholders`, then reloads `paneId` so the availability badges follow, even when a
 * download failed part-way.
 */
export async function downloadAndReload(
  client: Pick<WorkspaceClient, 'downloadEntry'>,
  navigation: { load(paneId: PaneId): Promise<unknown> },
  paneId: PaneId | undefined,
  placeholders: readonly EntrySummary[],
): Promise<void> {
  try {
    await downloadPlaceholders(client, placeholders);
  } finally {
    if (paneId !== undefined) await navigation.load(paneId);
  }
}
