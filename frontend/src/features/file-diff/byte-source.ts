/** A file's bytes, fetched in pages as the hex view scrolls over them. */
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { Location } from '../../models';

export type RangeClient = Pick<WorkspaceClient, 'readFileRange'>;

export const BYTE_PAGE = 16 * 1024;
const MAX_PAGES = 64;

export interface ByteSource {
  /** The byte at `offset`; `undefined` while it loads or past the end. */
  byte(offset: number): number | undefined;
  /** Fetches the pages holding `start..end`. */
  ensure(start: number, end: number): void;
  failed(): boolean;
  dispose(): void;
}

export function createByteSource(
  client: RangeClient,
  location: Location,
  size: number,
  redraw: () => void,
): ByteSource {
  const pages = new Map<number, ArrayLike<number>>();
  const loading = new Set<number>();
  const abort = new AbortController();
  let failed = false;

  function fetch(page: number): void {
    loading.add(page);
    client
      .readFileRange({ location, offset: page * BYTE_PAGE, length: BYTE_PAGE }, abort.signal)
      .then((chunk) => {
        if (abort.signal.aborted) return;
        pages.set(page, chunk.data);
        for (const oldest of pages.keys()) {
          if (pages.size <= MAX_PAGES) break;
          pages.delete(oldest);
        }
        loading.delete(page);
        redraw();
      })
      .catch(() => {
        if (abort.signal.aborted) return;
        failed = true;
        redraw();
      });
  }

  return {
    byte: (offset) => pages.get(Math.floor(offset / BYTE_PAGE))?.[offset % BYTE_PAGE],
    ensure: (start, end) => {
      if (failed) return;
      const last = Math.floor((Math.min(end, size) - 1) / BYTE_PAGE);
      for (let page = Math.floor(start / BYTE_PAGE); page <= last; page++) {
        if (!pages.has(page) && !loading.has(page)) fetch(page);
      }
    },
    failed: () => failed,
    dispose: () => abort.abort(),
  };
}
