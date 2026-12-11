import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { EntrySummary, PaneId } from '../../models';

/** The files among `entries` whose local copy can be freed, in selection order (task 0164, phase 3). */
export function freeableCopiesIn(entries: readonly EntrySummary[]): readonly EntrySummary[] {
  return entries.filter(
    (entry) => entry.kind === 'file' && entry.availability === 'localEvictable',
  );
}

/**
 * Frees the local copy of each entry, one at a time, stopping at the first failure. Reloads
 * `paneId` afterwards so the badges follow, even when a free failed part-way.
 */
export async function freeLocalCopiesAndReload(
  client: Pick<WorkspaceClient, 'freeLocalSpace'>,
  navigation: { load(paneId: PaneId): Promise<unknown> },
  paneId: PaneId | undefined,
  entries: readonly EntrySummary[],
): Promise<void> {
  try {
    for (const entry of entries) {
      await client.freeLocalSpace(entry.location);
    }
  } finally {
    if (paneId !== undefined) await navigation.load(paneId);
  }
}
