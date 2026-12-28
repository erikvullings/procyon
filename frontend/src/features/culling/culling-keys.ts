import type { EntryId, EntrySummary } from '../../models';
import { isPhotoEntry } from '../directory-table/photos-layout';
import { cullingCommandForKey } from './culling-model';
import { MAX_COMPARE, MIN_COMPARE, type PaneCulling } from './pane-culling';

export interface CullingKeyContext {
  readonly culling: PaneCulling;
  readonly entries: readonly EntrySummary[];
  readonly cursorIndex: number | undefined;
  readonly selectedEntryIds: ReadonlySet<EntryId>;
  /** The entry after the cursor in display order. */
  readonly nextEntry: () => EntrySummary | undefined;
  readonly previousEntry: () => EntrySummary | undefined;
  readonly moveCursor: (entry: EntrySummary) => void;
}

/** The selected photos, in display order. */
export function selectedPhotos(
  entries: readonly EntrySummary[],
  selected: ReadonlySet<EntryId>,
): readonly EntrySummary[] {
  return entries.filter((entry) => selected.has(entry.id) && isPhotoEntry(entry));
}

/** Handles 0–9, P, X, U and C on the photo under the cursor; true when the key was one of them. */
export function handleCullingKey(event: KeyboardEvent, context: CullingKeyContext): boolean {
  if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return false;
  const { culling, entries, cursorIndex } = context;
  const cursor = cursorIndex === undefined ? undefined : entries[cursorIndex];
  const selected = selectedPhotos(entries, context.selectedEntryIds);
  if (event.key.toLowerCase() === 'c') {
    if (selected.length < MIN_COMPARE || selected.length > MAX_COMPARE) return false;
    event.preventDefault();
    culling.compare(selected);
    return true;
  }
  const command = cullingCommandForKey(event.key);
  if (command === undefined || cursor === undefined || !isPhotoEntry(cursor)) return false;
  event.preventDefault();
  if (event.repeat) return true;
  // The whole selection when the cursor is part of it, otherwise just the cursor's photo.
  const targets = context.selectedEntryIds.has(cursor.id) ? selected : [cursor];
  // Decided before the write, which may filter the photo away.
  const leaves = !culling.staysShown(cursor, command);
  const single = targets.length === 1;
  const next = single ? context.nextEntry() : undefined;
  const following = next ?? (leaves && single ? context.previousEntry() : undefined);
  culling.apply(targets, command);
  if (following !== undefined && (culling.advance || leaves)) context.moveCursor(following);
  return true;
}
