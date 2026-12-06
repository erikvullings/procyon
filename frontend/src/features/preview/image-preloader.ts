import type { EntrySummary } from '../../models';
import { resolvePreviewKind } from './content-preview';

/** Reads a whole image as a `data:` URI; aborted when its entry is evicted. */
export type ReadImage = (entry: EntrySummary, signal: AbortSignal) => Promise<string>;

export interface ImagePreloader {
  /** Starts reading `entry` in the background if it is an image not already cached. */
  preload(entry: EntrySummary): void;
  /**
   * Removes and returns a pending/finished read for `entry`; the viewer owns it from then on.
   * Aborting `signal` (the viewer was replaced or disposed) cancels a read still in flight.
   */
  take(entry: EntrySummary, signal?: AbortSignal): Promise<string> | undefined;
  /** Aborts and forgets everything. */
  clear(): void;
}

interface Slot {
  readonly controller: AbortController;
  readonly promise: Promise<string>;
}

/**
 * Small bounded cache that warms the gallery's neighbouring images so paging shows them at once
 * (task 0311). Oldest reads are evicted and aborted past `capacity`; failures just drop out.
 */
export function createImagePreloader(read: ReadImage, capacity = 3): ImagePreloader {
  const slots = new Map<string, Slot>();
  const keyOf = (entry: EntrySummary) => `${entry.location.providerId}\n${entry.location.uri}`;

  function drop(key: string, abort: boolean): void {
    const slot = slots.get(key);
    if (slot === undefined) return;
    slots.delete(key);
    if (abort) slot.controller.abort();
  }

  return {
    preload(entry) {
      if (resolvePreviewKind(entry) !== 'image') return;
      const key = keyOf(entry);
      if (slots.has(key)) return;
      const controller = new AbortController();
      const promise = read(entry, controller.signal);
      slots.set(key, { controller, promise });
      promise.catch(() => {
        if (slots.get(key)?.promise === promise) drop(key, false);
      });
      while (slots.size > capacity) {
        const oldest = slots.keys().next().value;
        if (oldest === undefined) break;
        drop(oldest, true);
      }
    },
    take(entry, signal) {
      const key = keyOf(entry);
      const slot = slots.get(key);
      if (slot === undefined) return undefined;
      slots.delete(key);
      signal?.addEventListener('abort', () => slot.controller.abort(), { once: true });
      return slot.promise;
    },
    clear() {
      for (const key of [...slots.keys()]) drop(key, true);
    },
  };
}
