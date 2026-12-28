/** The state of a two-file merge: both buffers, the hunks between them and the current one. */
import {
  type EditableFileClient,
  type EditedFile,
  type EditSession,
  isDirty,
  type NamedLocation,
  openEditedFile,
  saveIfDirty,
} from './edit-session';
import { type CompareOptions, copyHunk, diffLines, type Hunk, type Side } from './line-diff';

export interface MergeSession extends EditSession {
  readonly files: Readonly<Record<Side, EditedFile>>;
  /** Whether a side is never written, so nothing is copied into it either. */
  readOnly(side: Side): boolean;
  /** Differences between the buffers as they are now. */
  hunks(): readonly Hunk[];
  /** Index of the current hunk, or -1. */
  current(): number;
  setOptions(options: CompareOptions): void;
  go(direction: 1 | -1): void;
  /** The pending scroll request from {@link go}; reading it clears it. */
  takeReveal(): number | undefined;
  /** Makes the hunk at or around `line` of one side current. */
  cursorAt(side: Side, line: number): void;
  /** Replaces the hunk in the `to` buffer with the other side's lines. */
  copy(to: Side, index?: number): void;
}

export function createMergeSession(
  client: EditableFileClient,
  request: { readonly left: NamedLocation; readonly right: NamedLocation },
  redraw: () => void,
): MergeSession {
  const files = {
    left: openEditedFile(client, request.left, redraw),
    right: openEditedFile(client, request.right, redraw),
  };
  let options: CompareOptions = {};
  let current = -1;
  let reveal: number | undefined;
  let memo:
    | { left: string; right: string; options: CompareOptions; hunks: readonly Hunk[] }
    | undefined;

  const contents = () => {
    const left = files.left.state();
    const right = files.right.state();
    return left.status === 'ready' && right.status === 'ready'
      ? { left: left.content, right: right.content }
      : undefined;
  };

  const hunks = (): readonly Hunk[] => {
    const text = contents();
    if (text === undefined) return [];
    if (memo?.left !== text.left || memo.right !== text.right || memo.options !== options) {
      memo = {
        ...text,
        options,
        hunks: diffLines(text.left.split('\n'), text.right.split('\n'), options),
      };
    }
    return memo.hunks;
  };

  const index = () => Math.min(current, hunks().length - 1);

  const readOnly = (side: Side): boolean => request[side].readOnly === true;

  return {
    files,
    readOnly,
    hunks,
    current: index,
    setOptions: (next) => {
      // The view sets them on every redraw; a new object alone must not diff again.
      if (
        next.ignoreWhitespace !== options.ignoreWhitespace ||
        next.ignoreCase !== options.ignoreCase
      ) {
        options = next;
      }
    },
    go: (direction) => {
      const count = hunks().length;
      if (count === 0) return;
      const from = index();
      current = from < 0 && direction < 0 ? count - 1 : (from + direction + count) % count;
      reveal = current;
    },
    takeReveal: () => {
      const pending = reveal;
      reveal = undefined;
      return pending;
    },
    cursorAt: (side, line) => {
      const found = hunks().findIndex((hunk) =>
        side === 'left'
          ? line >= hunk.aStart && line < Math.max(hunk.aEnd, hunk.aStart + 1)
          : line >= hunk.bStart && line < Math.max(hunk.bEnd, hunk.bStart + 1),
      );
      if (found >= 0) current = found;
    },
    copy: (to, at = index()) => {
      const hunk = hunks()[at];
      const text = contents();
      if (hunk === undefined || text === undefined || readOnly(to)) return;
      files[to].controller.setContent(copyHunk(text.left, text.right, hunk, to));
      current = at;
      // The next change takes this one's place, possibly out of sight.
      reveal = hunks().length > 0 ? index() : undefined;
    },
    get dirty() {
      return isDirty(files.left) || isDirty(files.right);
    },
    saveAll: async () => {
      // Both are attempted: one side's conflict must not leave the other unsaved.
      const saved = await Promise.all([saveIfDirty(files.left), saveIfDirty(files.right)]);
      return saved.every(Boolean);
    },
    dispose: () => {
      files.left.controller.dispose();
      files.right.controller.dispose();
    },
  };
}
