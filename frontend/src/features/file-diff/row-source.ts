/** The rows of a text diff: all at hand for small files, fetched page by page for large ones. */
import type { OperationClient } from '../../api/client/operation-client.ts';
import { errorText } from '../../i18n';
import type { DiffRow, FileDiffResult } from '../../models';
import { failureReason } from '../editor/file-editor-controller';

export const PAGE_ROWS = 200;
/** Pages kept; the least recently shown go first. */
const MAX_PAGES = 30;

export interface RowSource {
  /** `undefined` while the row is being fetched. */
  row(index: number): DiffRow | undefined;
  /** Fetches the pages holding rows `start..end`. */
  ensure(start: number, end: number): void;
  /** Why rows can no longer be read, if so. */
  failure(): string | undefined;
  dispose(): void;
}

export interface RowSourceEvents {
  /**
   * The backend dropped its index of the two files. Compares them again, showing row `row`, and
   * returns true; false if it will not, so the failure is shown.
   */
  readonly onExpired?: (row: number) => boolean;
  /** Rows were read, so the index in use works. */
  readonly onFetched?: () => void;
}

export function createRowSource(
  client: Pick<OperationClient, 'diffRows' | 'closeDiff'>,
  result: FileDiffResult,
  redraw: () => void,
  events: RowSourceEvents = {},
): RowSource {
  const { windowId, rows, totalRows } = result;
  if (windowId == null) {
    return {
      row: (index) => rows[index],
      ensure: () => {},
      failure: () => undefined,
      dispose: () => {},
    };
  }
  const pages = new Map<number, readonly DiffRow[]>();
  const loading = new Set<number>();
  const abort = new AbortController();
  let failed: string | undefined;
  let expired = false;
  /** The middle of the rows last asked for. */
  let shown = 0;
  // Only whole pages of the first answer can stand in for a fetch.
  for (let page = 0; (page + 1) * PAGE_ROWS <= rows.length; page++) {
    pages.set(page, rows.slice(page * PAGE_ROWS, (page + 1) * PAGE_ROWS));
  }

  function fetch(page: number, id: string): void {
    loading.add(page);
    client
      .diffRows(id, page * PAGE_ROWS, PAGE_ROWS, abort.signal)
      .then((fetched) => {
        if (abort.signal.aborted) return;
        pages.set(page, fetched);
        for (const oldest of pages.keys()) {
          if (pages.size <= MAX_PAGES) break;
          pages.delete(oldest);
        }
        loading.delete(page);
        events.onFetched?.();
        redraw();
      })
      .catch((error: unknown) => {
        if (abort.signal.aborted || expired) return;
        if (failureReason(error) === 'diffSessionExpired') {
          expired = true;
          if (events.onExpired?.(shown) === true) return;
        }
        failed = errorText(error);
        redraw();
      });
  }

  return {
    row: (index) => pages.get(Math.floor(index / PAGE_ROWS))?.[index % PAGE_ROWS],
    ensure: (start, end) => {
      if (failed !== undefined || expired) return;
      shown = Math.floor((start + end) / 2);
      const last = Math.floor((Math.min(end, totalRows) - 1) / PAGE_ROWS);
      for (let page = Math.floor(start / PAGE_ROWS); page <= last; page++) {
        const kept = pages.get(page);
        if (kept !== undefined) {
          // Shown again: move it behind the pages that may be dropped.
          pages.delete(page);
          pages.set(page, kept);
        } else if (!loading.has(page)) {
          fetch(page, windowId);
        }
      }
    },
    failure: () => failed,
    dispose: () => {
      abort.abort();
      void client.closeDiff(windowId).catch(() => {});
    },
  };
}
