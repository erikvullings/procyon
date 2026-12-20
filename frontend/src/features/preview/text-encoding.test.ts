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
    expect(detectTextEncoding(bytes.subarray(0, bytes.length - 1), false).label).toBe(
      'windows-1252',
    );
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
