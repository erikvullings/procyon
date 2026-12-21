/**
 * Which text encoding a file is in, and how to decode it (task 0503). Detection order: a byte order
 * mark, then UTF-16 without one (every other byte is zero for mostly-ASCII text), then UTF-8 when
 * the bytes are valid UTF-8, else Windows-1252 as the usual legacy fallback. The label is what
 * `TextDecoder` accepts, so decoding needs no extra library.
 */

export type TextEncodingLabel =
  | 'utf-8'
  | 'utf-16le'
  | 'utf-16be'
  | 'windows-1252'
  | 'iso-8859-2'
  | 'iso-8859-15'
  | 'shift_jis'
  | 'euc-kr'
  | 'gb18030'
  | 'big5'
  | 'koi8-r';

/** The encodings a person can pick when detection is wrong. */
export const COMMON_ENCODINGS: readonly TextEncodingLabel[] = [
  'utf-8',
  'utf-16le',
  'utf-16be',
  'windows-1252',
  'iso-8859-2',
  'iso-8859-15',
  'shift_jis',
  'euc-kr',
  'gb18030',
  'big5',
  'koi8-r',
];

/** Whether `TextDecoder` knows `label`, so a typed-in encoding name can be used. */
export function isDecodableLabel(label: string): boolean {
  try {
    new TextDecoder(label);
    return label !== '';
  } catch {
    return false;
  }
}

export interface DetectedEncoding {
  label: TextEncodingLabel;
  /** Bytes of byte order mark at the start of the file, to skip when decoding. */
  bomLength: number;
}

const SAMPLE_BYTES = 4096;

function utf16WithoutBom(bytes: Uint8Array): TextEncodingLabel | undefined {
  const length = Math.min(bytes.length, SAMPLE_BYTES) & ~1;
  if (length < 16) return undefined;
  let evenZeros = 0;
  let oddZeros = 0;
  for (let index = 0; index < length; index += 2) {
    if (bytes[index] === 0) evenZeros += 1;
    if (bytes[index + 1] === 0) oddZeros += 1;
  }
  const units = length / 2;
  const [most, least] = evenZeros >= oddZeros ? [evenZeros, oddZeros] : [oddZeros, evenZeros];
  if (most * 10 < units * 3 || least * 20 > units) return undefined;
  // Zero high bytes come first in big endian: the zeros sit on even offsets.
  return evenZeros > oddZeros ? 'utf-16be' : 'utf-16le';
}

function isValidUtf8(bytes: Uint8Array): boolean {
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    return true;
  } catch {
    return false;
  }
}

/**
 * The encoding of a file from its first bytes. `truncated` says the sample ends mid-file, so a
 * multi-byte character cut at the end is not mistaken for invalid UTF-8.
 */
export function detectTextEncoding(bytes: Uint8Array, truncated = false): DetectedEncoding {
  if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) {
    return { label: 'utf-8', bomLength: 3 };
  }
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return { label: 'utf-16le', bomLength: 2 };
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return { label: 'utf-16be', bomLength: 2 };
  const guessed = utf16WithoutBom(bytes);
  if (guessed !== undefined) return { label: guessed, bomLength: 0 };
  // Drop up to 3 trailing bytes of a character the sample cut in half.
  let end = bytes.length;
  if (truncated) {
    let back = 0;
    while (back < 3 && end - back > 0 && ((bytes[end - back - 1] ?? 0) & 0xc0) === 0x80) back += 1;
    if (back < 3 && end - back > 0 && ((bytes[end - back - 1] ?? 0) & 0xc0) === 0xc0) back += 1;
    end -= back;
  }
  if (isValidUtf8(bytes.subarray(0, end))) return { label: 'utf-8', bomLength: 0 };
  return { label: legacyMultiByte(bytes.subarray(0, end)) ?? 'windows-1252', bomLength: 0 };
}

function decodesCleanly(bytes: Uint8Array, label: TextEncodingLabel): string | undefined {
  try {
    return new TextDecoder(label, { fatal: true }).decode(bytes);
  } catch {
    return undefined;
  }
}

/** Frequent characters per script: the double-byte tables overlap, so the text must read as the script. */
const COMMON: [TextEncodingLabel, RegExp][] = [
  ['shift_jis', /[\u3040-\u309f\u30a0-\u30ff]/g],
  ['euc-kr', /[의이는다에을를가하고은도로니지]/g],
  ['gb18030', /[的是了在不我你他这中文们个国人有说]/g],
  ['big5', /[的是了在不我你他這中文們個國人有說]/g],
];

/**
 * A legacy double-byte encoding when the bytes decode without error as one and the result reads as
 * that script (kana, frequent Hangul syllables, frequent simplified or traditional ideographs; the
 * one with the most hits wins). Western single-byte text rarely forms valid pairs, so it falls
 * through to Windows-1252. At least 8 non-ASCII bytes are needed to guess at all.
 */
function legacyMultiByte(bytes: Uint8Array): TextEncodingLabel | undefined {
  let high = 0;
  for (const byte of bytes) if (byte >= 0x80) high += 1;
  if (high < 8) return undefined;
  let best: TextEncodingLabel | undefined;
  let bestHits = 0;
  for (const [label, common] of COMMON) {
    const text = decodesCleanly(bytes, label);
    const hits = text?.match(common)?.length ?? 0;
    if (hits > bestHits) {
      best = label;
      bestHits = hits;
    }
  }
  return best;
}

/** Decodes `bytes` in `encoding`, skipping its byte order mark. */
export function decodeText(bytes: Uint8Array, encoding: DetectedEncoding): string {
  return new TextDecoder(encoding.label).decode(bytes.subarray(encoding.bomLength));
}

/** Line ending convention of a text. */
export type LineEnding = 'lf' | 'crlf' | 'cr' | 'mixed' | 'none';

export function detectLineEnding(text: string): LineEnding {
  const crlf = (text.match(/\r\n/g) ?? []).length;
  const lf = (text.match(/\n/g) ?? []).length - crlf;
  const cr = (text.match(/\r/g) ?? []).length - crlf;
  const kinds = [crlf, lf, cr].filter((count) => count > 0).length;
  if (kinds === 0) return 'none';
  if (kinds > 1) return 'mixed';
  return crlf > 0 ? 'crlf' : lf > 0 ? 'lf' : 'cr';
}
