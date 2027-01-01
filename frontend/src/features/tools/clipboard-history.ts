/**
 * The clipboard history where the host cannot watch the clipboard (a browser): what the Toolbox
 * itself has read, in memory until the page closes.
 */
import type { ClipboardContent } from './clipboard-content';

export interface ClipboardHistoryEntry {
  readonly id: number;
  /** Milliseconds since the Unix epoch. */
  readonly capturedAt: number;
  readonly content: ClipboardContent;
}

const MAX_ENTRIES = 50;

function same(left: ClipboardContent, right: ClipboardContent): boolean {
  if (left.kind === 'text') return right.kind === 'text' && left.text === right.text;
  if (left.kind === 'files')
    return right.kind === 'files' && left.names.join('\n') === right.names.join('\n');
  return (
    right.kind === 'image' &&
    left.bytes.length === right.bytes.length &&
    left.bytes.every((byte, index) => byte === right.bytes[index])
  );
}

export function createSessionHistory(now: () => number = Date.now) {
  let entries: readonly ClipboardHistoryEntry[] = [];
  let lastId = 0;
  return {
    entries: (): readonly ClipboardHistoryEntry[] => entries,
    record(content: ClipboardContent): void {
      lastId += 1;
      entries = [
        { id: lastId, capturedAt: now(), content },
        ...entries.filter((entry) => !same(entry.content, content)),
      ].slice(0, MAX_ENTRIES);
    },
    clear(): void {
      entries = [];
    },
  };
}

/** Shared by all Toolbox tabs of this page. */
export const sessionHistory = createSessionHistory();
