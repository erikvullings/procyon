/** Three-way line merge: changes from both sides of a common base, conflicts marked. */
import { conflictBlock } from './conflict-markers';
import { diffLines, type Hunk } from './line-diff';

interface Change extends Hunk {
  readonly from: 'ours' | 'theirs';
}

/**
 * Lines of one side for base lines `start..end`, given that side's changes within them: unchanged
 * base lines in between are kept.
 */
function sideLines(
  base: readonly string[],
  side: readonly string[],
  changes: readonly Change[],
  start: number,
  end: number,
): readonly string[] {
  const lines: string[] = [];
  let at = start;
  for (const change of changes) {
    lines.push(...base.slice(at, change.aStart), ...side.slice(change.bStart, change.bEnd));
    at = change.aEnd;
  }
  lines.push(...base.slice(at, end));
  return lines;
}

const same = (a: readonly string[], b: readonly string[]) =>
  a.length === b.length && a.every((line, index) => line === b[index]);

export function mergeThreeWay(
  baseText: string,
  oursText: string,
  theirsText: string,
  names: { readonly ours: string; readonly theirs: string },
): string {
  const base = baseText.split('\n');
  const ours = oursText.split('\n');
  const theirs = theirsText.split('\n');
  const changes: Change[] = [
    ...diffLines(base, ours).map((hunk) => ({ ...hunk, from: 'ours' as const })),
    ...diffLines(base, theirs).map((hunk) => ({ ...hunk, from: 'theirs' as const })),
  ].sort((a, b) => a.aStart - b.aStart || a.aEnd - b.aEnd);

  const result: string[] = [];
  let done = 0;
  let index = 0;
  while (index < changes.length) {
    const first = changes[index] as Change;
    const region = [first];
    let end = first.aEnd;
    // Changes that overlap or touch are one region, as in git.
    while (index + region.length < changes.length) {
      const next = changes[index + region.length] as Change;
      if (next.aStart > end) break;
      region.push(next);
      end = Math.max(end, next.aEnd);
    }
    index += region.length;
    result.push(...base.slice(done, first.aStart));
    done = end;
    const mine = region.filter((change) => change.from === 'ours');
    const other = region.filter((change) => change.from === 'theirs');
    const oursLines = sideLines(base, ours, mine, first.aStart, end);
    const theirsLines = sideLines(base, theirs, other, first.aStart, end);
    if (other.length === 0 || same(oursLines, theirsLines)) result.push(...oursLines);
    else if (mine.length === 0) result.push(...theirsLines);
    else result.push(...conflictBlock(oursLines, theirsLines, names));
  }
  result.push(...base.slice(done));
  return result.join('\n');
}
