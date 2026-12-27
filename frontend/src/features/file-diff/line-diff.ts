/**
 * Line diff of two editor buffers, for merging: the backend diffs files, but a merge compares the
 * text as it is being edited. Lines are those of `text.split('\n')`, so a missing final newline is
 * a difference like any other and copying a hunk never adds or drops one by accident.
 */

/** Lines `aStart..aEnd` of the first text correspond to lines `bStart..bEnd` of the second. */
export interface Hunk {
  readonly aStart: number;
  readonly aEnd: number;
  readonly bStart: number;
  readonly bEnd: number;
}

export interface CompareOptions {
  readonly ignoreWhitespace?: boolean;
  readonly ignoreCase?: boolean;
}

/** Beyond this edit distance a region is shown as one change rather than aligned. */
const MAX_EDIT_DISTANCE = 3000;

function lineKeys(lines: readonly string[], options: CompareOptions): readonly string[] {
  if (options.ignoreWhitespace !== true && options.ignoreCase !== true) return lines;
  return lines.map((line) => {
    let key =
      options.ignoreWhitespace === true ? line.trim().split(/\s+/u).join(' ') : (line as string);
    if (options.ignoreCase === true) key = key.toLowerCase();
    return key;
  });
}

/** Myers' O(ND) alignment of the two middles; `undefined` when they differ too much. */
function matches(
  a: readonly string[],
  b: readonly string[],
): readonly (readonly [number, number])[] | undefined {
  const limit = Math.min(a.length + b.length, MAX_EDIT_DISTANCE);
  const offset = limit + 1;
  const v = new Int32Array(2 * limit + 3);
  const trace: Int32Array[] = [];
  for (let d = 0; d <= limit; d++) {
    trace.push(v.slice(offset - d, offset + d + 1));
    for (let k = -d; k <= d; k += 2) {
      const down = k === -d || (k !== d && (v[offset + k - 1] ?? 0) < (v[offset + k + 1] ?? 0));
      let x = down ? (v[offset + k + 1] ?? 0) : (v[offset + k - 1] ?? 0) + 1;
      let y = x - k;
      while (x < a.length && y < b.length && a[x] === b[y]) {
        x++;
        y++;
      }
      v[offset + k] = x;
      if (x >= a.length && y >= b.length) return backtrack(trace, a.length, b.length);
    }
  }
  return undefined;
}

function backtrack(
  trace: readonly Int32Array[],
  endX: number,
  endY: number,
): (readonly [number, number])[] {
  const pairs: (readonly [number, number])[] = [];
  let x = endX;
  let y = endY;
  for (let d = trace.length - 1; d >= 0; d--) {
    // `trace[d]` is the frontier before round `d`, indexed by diagonal + d.
    const frontier = trace[d];
    if (frontier === undefined) break;
    const k = x - y;
    let previousX = 0;
    let previousY = 0;
    if (d > 0) {
      const down = k === -d || (k !== d && (frontier[d + k - 1] ?? 0) < (frontier[d + k + 1] ?? 0));
      const previousK = down ? k + 1 : k - 1;
      previousX = frontier[d + previousK] ?? 0;
      previousY = previousX - previousK;
    }
    while (x > previousX && y > previousY) {
      x--;
      y--;
      // A snake runs only along matching lines; the single edit step stops the loop.
      pairs.push([x, y]);
    }
    x = previousX;
    y = previousY;
  }
  return pairs.reverse();
}

export function diffLines(
  first: readonly string[],
  second: readonly string[],
  options: CompareOptions = {},
): readonly Hunk[] {
  const a = lineKeys(first, options);
  const b = lineKeys(second, options);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  if (start === endA && start === endB) return [];
  const middleA = a.slice(start, endA);
  const middleB = b.slice(start, endB);
  const hunks: Hunk[] = [];
  let nextA = 0;
  let nextB = 0;
  const pairs = matches(middleA, middleB) ?? [];
  for (const [x, y] of [...pairs, [middleA.length, middleB.length] as const]) {
    if (x > nextA || y > nextB) {
      hunks.push({
        aStart: start + nextA,
        aEnd: start + x,
        bStart: start + nextB,
        bEnd: start + y,
      });
    }
    nextA = x + 1;
    nextB = y + 1;
  }
  return hunks;
}

export type Side = 'left' | 'right';

/** The text of `target` with one hunk replaced by the other side's lines. */
export function copyHunk(left: string, right: string, hunk: Hunk, to: Side): string {
  const leftLines = left.split('\n');
  const rightLines = right.split('\n');
  if (to === 'right') {
    rightLines.splice(
      hunk.bStart,
      hunk.bEnd - hunk.bStart,
      ...leftLines.slice(hunk.aStart, hunk.aEnd),
    );
    return rightLines.join('\n');
  }
  leftLines.splice(
    hunk.aStart,
    hunk.aEnd - hunk.aStart,
    ...rightLines.slice(hunk.bStart, hunk.bEnd),
  );
  return leftLines.join('\n');
}

/** The line of the other text shown beside `line`, for scrolling two buffers together. */
export function correspondingLine(hunks: readonly Hunk[], line: number, from: Side): number {
  let shift = 0;
  for (const hunk of hunks) {
    const [start, end, otherStart, otherEnd] =
      from === 'left'
        ? [hunk.aStart, hunk.aEnd, hunk.bStart, hunk.bEnd]
        : [hunk.bStart, hunk.bEnd, hunk.aStart, hunk.aEnd];
    if (line < start) break;
    if (line < end)
      return Math.min(otherStart + (line - start), Math.max(otherStart, otherEnd - 1));
    shift = otherEnd - end;
  }
  return line + shift;
}
