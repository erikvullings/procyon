import { describe, expect, it } from 'vitest';
import { decodeText, detectLineEnding, detectTextEncoding } from './text-encoding';

const utf16 = (text: string, littleEndian: boolean, bom: boolean): Uint8Array => {
  const units = [...text].map((char) => char.charCodeAt(0));
  const out = new Uint8Array((units.length + (bom ? 1 : 0)) * 2);
  const view = new DataView(out.buffer);
  let at = 0;
  if (bom) {
    view.setUint16(at, 0xfeff, littleEndian);
    at += 2;
  }
  for (const unit of units) {
    view.setUint16(at, unit, littleEndian);
    at += 2;
  }
  return out;
};

describe('detectTextEncoding', () => {
  const text = 'Hello, wereld\r\nSecond line\r\n';

  it('reads UTF-16 with a byte order mark in both byte orders', () => {
    for (const little of [true, false]) {
      const bytes = utf16(text, little, true);
      const detected = detectTextEncoding(bytes);
      expect(detected.label).toBe(little ? 'utf-16le' : 'utf-16be');
      expect(decodeText(bytes, detected)).toBe(text);
    }
  });

  it('recognises UTF-16 without a byte order mark by its zero bytes', () => {
    for (const little of [true, false]) {
      const bytes = utf16(text, little, false);
      const detected = detectTextEncoding(bytes);
      expect(detected.label).toBe(little ? 'utf-16le' : 'utf-16be');
      expect(decodeText(bytes, detected)).toBe(text);
    }
  });

  it('keeps UTF-8, with and without a byte order mark', () => {
    const plain = new TextEncoder().encode('Café — naïve');
    expect(detectTextEncoding(plain)).toEqual({ label: 'utf-8', bomLength: 0 });
    const marked = Uint8Array.from([0xef, 0xbb, 0xbf, ...plain]);
    const detected = detectTextEncoding(marked);
    expect(detected).toEqual({ label: 'utf-8', bomLength: 3 });
    expect(decodeText(marked, detected)).toBe('Café — naïve');
  });

  it('falls back to Windows-1252 for bytes that are not UTF-8', () => {
    const bytes = Uint8Array.from([0x43, 0x61, 0x66, 0xe9]); // "Café"
    const detected = detectTextEncoding(bytes);
    expect(detected.label).toBe('windows-1252');
    expect(decodeText(bytes, detected)).toBe('Café');
  });

  it('does not call UTF-8 invalid because a sample cut a character in half', () => {
    const bytes = new TextEncoder().encode('日本語');
    expect(detectTextEncoding(bytes.subarray(0, bytes.length - 1), true).label).toBe('utf-8');
    expect(detectTextEncoding(bytes.subarray(0, bytes.length - 1), false).label).not.toBe('utf-8');
  });

  it('detects legacy double-byte encodings from their script', () => {
    expect(
      detectTextEncoding(
        Uint8Array.from([
          0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea, 0x82, 0xcc, 0x83, 0x65, 0x83, 0x4c, 0x83, 0x58, 0x83,
          0x67, 0x82, 0xc5, 0x82, 0xb7, 0x81, 0x42, 0x82, 0xb1, 0x82, 0xea, 0x82, 0xcd, 0x93, 0xfa,
          0x96, 0x7b, 0x8c, 0xea,
        ]),
      ).label,
    ).toBe('shift_jis');
    expect(
      detectTextEncoding(
        Uint8Array.from([
          0xbe, 0xc8, 0xb3, 0xe7, 0xc7, 0xcf, 0xbc, 0xbc, 0xbf, 0xe4, 0x20, 0xbc, 0xbc, 0xb0, 0xe8,
          0xc0, 0xd4, 0xb4, 0xcf, 0xb4, 0xd9, 0x20, 0xc5, 0xd7, 0xbd, 0xba, 0xc6, 0xae,
        ]),
      ).label,
    ).toBe('euc-kr');
    expect(
      detectTextEncoding(
        Uint8Array.from([
          0xc4, 0xe3, 0xba, 0xc3, 0xca, 0xc0, 0xbd, 0xe7, 0xa3, 0xac, 0xd5, 0xe2, 0xca, 0xc7, 0xd6,
          0xd0, 0xce, 0xc4, 0xce, 0xc4, 0xb1, 0xbe, 0xb2, 0xe2, 0xca, 0xd4,
        ]),
      ).label,
    ).toBe('gb18030');
    expect(
      detectTextEncoding(
        Uint8Array.from([
          0xa7, 0x41, 0xa6, 0x6e, 0xa5, 0x40, 0xac, 0xc9, 0xa1, 0x41, 0xb3, 0x6f, 0xac, 0x4f, 0xa4,
          0xa4, 0xa4, 0xe5, 0xa4, 0xe5, 0xa5, 0xbb, 0xb4, 0xfa, 0xb8, 0xd5,
        ]),
      ).label,
    ).toBe('big5');
  });

  it('keeps short accented Western text as Windows-1252', () => {
    const bytes = Uint8Array.from([
      0x43, 0x61, 0x66, 0xe9, 0x20, 0x6e, 0x61, 0xef, 0x76, 0x65, 0x20, 0xe9, 0xe8, 0xe0, 0x20,
      0xfc, 0xdf,
    ]);
    expect(detectTextEncoding(bytes).label).toBe('windows-1252');
  });

  it('decodes a Shift_JIS file once the person picks that encoding', () => {
    const bytes = Uint8Array.from([0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea]); // 日本語
    expect(decodeText(bytes, { label: 'shift_jis', bomLength: 0 })).toBe('日本語');
  });
});

describe('detectLineEnding', () => {
  it('names the convention, or mixed', () => {
    expect(detectLineEnding('a\nb\n')).toBe('lf');
    expect(detectLineEnding('a\r\nb\r\n')).toBe('crlf');
    expect(detectLineEnding('a\rb\r')).toBe('cr');
    expect(detectLineEnding('a\r\nb\n')).toBe('mixed');
    expect(detectLineEnding('abc')).toBe('none');
  });
});
