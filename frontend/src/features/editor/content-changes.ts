/**
 * The edits that turn an editor's text into new text. Replacing the whole document would throw
 * the caret, selections and folds away, for example when saving trims trailing spaces.
 */
export interface TextChange {
  readonly from: number;
  readonly to: number;
  readonly insert: string;
}

/** The smallest single replacement turning `before` into `after`, offset by `at`. */
function replacement(before: string, after: string, at: number): TextChange {
  const limit = Math.min(before.length, after.length);
  let prefix = 0;
  while (prefix < limit && before[prefix] === after[prefix]) prefix += 1;
  let suffix = 0;
  while (suffix < limit - prefix && before.at(-1 - suffix) === after.at(-1 - suffix)) suffix += 1;
  return {
    from: at + prefix,
    to: at + before.length - suffix,
    insert: after.slice(prefix, after.length - suffix),
  };
}

export function contentChanges(before: string, after: string): readonly TextChange[] {
  if (before === after) return [];
  const addedNewline =
    after.endsWith('\n') && after.split('\n').length === before.split('\n').length + 1;
  const oldLines = before.split('\n');
  const newLines = (addedNewline ? after.slice(0, -1) : after).split('\n');
  // Line by line only when lines correspond one to one; otherwise one replacement.
  if (oldLines.length !== newLines.length) return [replacement(before, after, 0)];
  const changes: TextChange[] = [];
  let at = 0;
  for (const [index, line] of oldLines.entries()) {
    const next = newLines[index] ?? '';
    if (line !== next) changes.push(replacement(line, next, at));
    at += line.length + 1;
  }
  if (addedNewline) changes.push({ from: before.length, to: before.length, insert: '\n' });
  return changes;
}
