import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { EntrySummary, PaneId } from '../../models';

/** The OneDrive files among `entries`, in selection order (task 0164, phase 4). */
export function oneDriveFilesIn(entries: readonly EntrySummary[]): readonly EntrySummary[] {
  return entries.filter((entry) => entry.kind === 'file' && entry.cloudProvider === 'oneDrive');
}

/**
 * Keeps each OneDrive file on this device, one at a time, stopping at the first failure. Reloads
 * `paneId` afterwards so the badges follow, even when a request failed part-way.
 */
export async function keepDownloadedAndReload(
  client: Pick<WorkspaceClient, 'keepDownloaded'>,
  navigation: { load(paneId: PaneId): Promise<unknown> },
  paneId: PaneId | undefined,
  entries: readonly EntrySummary[],
): Promise<void> {
  try {
    for (const entry of entries) {
      await client.keepDownloaded(entry.location);
    }
  } finally {
    if (paneId !== undefined) await navigation.load(paneId);
  }
}
