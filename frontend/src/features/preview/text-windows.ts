/**
 * Where a text window of a large file starts and ends. Windows are read as bytes, so a cut that
 * lands anywhere can split a word, or a multi-byte character. These helpers move each cut to the
 * nearest break instead: a paragraph (a blank line) first, then a line, then a word.
 *
 * What a character boundary is depends on the file's encoding (task 0503):
 * - UTF-8 and the legacy single- and double-byte sets (Windows-1252, Shift_JIS, EUC-KR, GB18030,
 *   Big5, ...) keep the ASCII line feed and space as single bytes that never occur inside a
 *   multi-byte character, so a cut on one is a boundary.
 * - UTF-16 is read in 2-byte code units at even offsets from the file start (every window starts
 *   at an even offset), a break is the unit `0A 00` (LE) or `00 0A` (BE), and a cut never lands
 *   between the halves of a surrogate pair.
 */

import type { TextEncodingLabel } from './text-encoding';

const LINE_FEED = 0x0a;
const SPACE = 0x20;

/** Byte width of a code unit, and the byte order of UTF-16. */
function layoutOf(label: TextEncodingLabel): { unit: 1 | 2; bigEndian: boolean } {
  if (label === 'utf-16le') return { unit: 2, bigEndian: false };
  if (label === 'utf-16be') return { unit: 2, bigEndian: true };
  return { unit: 1, bigEndian: false };
}

/** Encodings whose characters take 1 to 4 bytes, so a bare cut can land inside one. */
const MULTI_BYTE: ReadonlySet<TextEncodingLabel> = new Set([
  'shift_jis',
  'euc-kr',
  'gb18030',
  'big5',
]);

/** UTF-8 continuation bytes are 10xxxxxx; a character never starts with one. */
function isContinuation(byte: number): boolean {
  return (byte & 0xc0) === 0x80;
}

/** Whether the code unit starting at `index` is the ASCII character `code`. */
function isChar(
  bytes: Uint8Array,
  index: number,
  code: number,
  layout: ReturnType<typeof layoutOf>,
): boolean {
  if (layout.unit === 1) return bytes[index] === code;
  return layout.bigEndian
    ? bytes[index] === 0 && bytes[index + 1] === code
    : bytes[index] === code && bytes[index + 1] === 0;
}

function decodesCleanly(bytes: Uint8Array, label: TextEncodingLabel): boolean {
  try {
    new TextDecoder(label, { fatal: true }).decode(bytes);
    return true;
  } catch {
    return false;
  }
}

/** A cut with no break to use: back off so it does not split a character of this encoding. */
function safeCut(bytes: Uint8Array, cut: number, lowest: number, label: TextEncodingLabel): number {
  const layout = layoutOf(label);
  if (layout.unit === 2) {
    let aligned = cut - (cut % 2);
    const high = layout.bigEndian ? bytes[aligned - 2] : bytes[aligned - 1];
    if (aligned - 2 >= lowest && high !== undefined && high >= 0xd8 && high <= 0xdb) aligned -= 2;
    return Math.max(lowest, aligned);
  }
  if (label === 'utf-8') {
    let at = cut;
    while (at > lowest && at < bytes.length && isContinuation(bytes[at] ?? 0)) at -= 1;
    return at;
  }
  if (MULTI_BYTE.has(label)) {
    // A character is at most 4 bytes: take the longest prefix that decodes without error.
    for (let back = 0; back < 4 && cut - back > lowest; back += 1) {
      if (decodesCleanly(bytes.subarray(0, cut - back), label)) return cut - back;
    }
  }
  return cut;
}

/**
 * The end of a window that should stop at a break: the last paragraph break in `bytes[floor, end)`,
 * else the last line break, else the last space, returned as the index just after it. Returns
 * `end` unchanged when the window has no break (at least `floor`), so a window never shrinks to
 * nothing, and it never ends inside a character of `label`.
 */
export function windowEndAtBreak(
  bytes: Uint8Array,
  floor: number,
  end: number,
  label: TextEncodingLabel = 'utf-8',
): number {
  const layout = layoutOf(label);
  const { unit } = layout;
  const lowest = Math.max(0, Math.min(floor, end));
  const last = end - (end % unit) - unit; // index of the final whole code unit
  const first = lowest + ((unit - (lowest % unit)) % unit);
  for (let index = last; index > first; index -= unit) {
    if (isChar(bytes, index, LINE_FEED, layout) && isChar(bytes, index - unit, LINE_FEED, layout)) {
      return index + unit;
    }
  }
  for (let index = last; index >= first; index -= unit) {
    if (isChar(bytes, index, LINE_FEED, layout)) return index + unit;
  }
  for (let index = last; index >= first; index -= unit) {
    if (isChar(bytes, index, SPACE, layout)) return index + unit;
  }
  return safeCut(bytes, end, lowest, label);
}

/**
 * The start of a window that should begin at a break: the first paragraph break (else line break,
 * else space) in `bytes[0, before)`, as the index just after it. Returns the first character start
 * when there is no break, so a window never begins inside a character.
 */
export function windowStartAtBreak(
  bytes: Uint8Array,
  before: number,
  label: TextEncodingLabel = 'utf-8',
): number {
  const layout = layoutOf(label);
  const { unit } = layout;
  const limit = Math.min(before, bytes.length);
  for (let index = unit; index < limit; index += unit) {
    if (isChar(bytes, index, LINE_FEED, layout) && isChar(bytes, index - unit, LINE_FEED, layout)) {
      return index + unit;
    }
  }
  for (let index = 0; index < limit; index += unit) {
    if (isChar(bytes, index, LINE_FEED, layout)) return index + unit;
  }
  for (let index = 0; index < limit; index += unit) {
    if (isChar(bytes, index, SPACE, layout)) return index + unit;
  }
  if (label === 'utf-8') {
    let start = 0;
    while (start < bytes.length && isContinuation(bytes[start] ?? 0)) start += 1;
    return start;
  }
  return 0;
}
