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
  return isValidUtf8(bytes.subarray(0, end))
    ? { label: 'utf-8', bomLength: 0 }
    : { label: 'windows-1252', bomLength: 0 };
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
