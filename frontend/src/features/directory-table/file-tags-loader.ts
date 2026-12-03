import m from 'mithril';

import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary, Location, TagColor } from '../../models';
import { MAX_TAG_LOCATIONS } from '../../models/file-tags';
import { isParentEntry } from '../panes/parent-entry';

type FileTagsClient = Pick<WorkspaceClient, 'fileTags'>;

const keyOf = (location: Location): string => `${location.providerId}\0${location.uri}`;

/** Lazily resolves Procyon's colour tags for the rows being drawn (task 0330). Rows asked for in
 * the same tick are fetched in one batch; untagged entries are cached as `[]` so they are not
 * asked for again until {@link invalidate} (after an edit, or when a tag folder refreshes). */
export class FileTagsLoader {
  private cache = new Map<string, readonly TagColor[]>();
  private readonly queued = new Map<string, Location>();
  private inflight = new Set<string>();
  private scheduled = false;
  /** Bumped by {@link invalidate} so an answer that was in flight meanwhile is dropped. */
  private generation = 0;

  constructor(
    private readonly client: FileTagsClient,
    private readonly redraw: () => void = m.redraw,
  ) {}

  /** The entry's colours, in palette order; empty while loading or when untagged. */
  colors(entry: EntrySummary): readonly TagColor[] {
    if (isParentEntry(entry.id)) return [];
    const key = keyOf(entry.location);
    const known = this.cache.get(key);
    if (known !== undefined) return known;
    if (!this.queued.has(key) && !this.inflight.has(key)) {
      this.queued.set(key, entry.location);
      this.schedule();
    }
    return [];
  }

  /** Drops every cached answer; visible rows ask again on their next draw. */
  invalidate(): void {
    this.generation += 1;
    this.cache = new Map();
    this.queued.clear();
    this.inflight = new Set();
    this.redraw();
  }

  private schedule(): void {
    if (this.scheduled) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      void this.flush();
    });
  }

  private async flush(): Promise<void> {
    const locations = [...this.queued.values()].slice(0, MAX_TAG_LOCATIONS);
    for (const location of locations) {
      this.queued.delete(keyOf(location));
      this.inflight.add(keyOf(location));
    }
    if (locations.length === 0) return;
    const generation = this.generation;
    let found = new Map<string, readonly TagColor[]>();
    try {
      const result = await this.client.fileTags({ locations });
      found = new Map(result.tags.map((row) => [keyOf(row.location), row.colors]));
    } catch {
      // A failed lookup shows no dots; the next invalidate retries.
    }
    if (generation !== this.generation) return;
    for (const location of locations) {
      const key = keyOf(location);
      this.inflight.delete(key);
      this.cache.set(key, found.get(key) ?? []);
    }
    if (this.queued.size > 0) this.schedule();
    this.redraw();
  }
}
