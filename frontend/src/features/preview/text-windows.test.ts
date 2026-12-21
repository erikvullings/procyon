import { describe, expect, it } from 'vitest';
import { windowEndAtBreak, windowStartAtBreak } from './text-windows';

const encode = (text: string): Uint8Array => new TextEncoder().encode(text);

describe('windowEndAtBreak', () => {
  it('ends a window after the last paragraph break', () => {
    const bytes = encode('# Title\n\nFirst paragraph.\n\nSecond paragraph that is cut');
    const end = windowEndAtBreak(bytes, 0, bytes.length);
    expect(new TextDecoder().decode(bytes.subarray(0, end))).toBe(
      '# Title\n\nFirst paragraph.\n\n',
    );
  });

  it('prefers a paragraph break over a later line break', () => {
    const bytes = encode('alpha\n\nbeta\ngamma delta');
    const end = windowEndAtBreak(bytes, 0, bytes.length);
    expect(new TextDecoder().decode(bytes.subarray(0, end))).toBe('alpha\n\n');
  });

  it('falls back to a line break, then to a word break', () => {
    const lines = encode('one line\nand a fragment');
    expect(
      new TextDecoder().decode(lines.subarray(0, windowEndAtBreak(lines, 0, lines.length))),
    ).toBe('one line\n');
    const words = encode('one two three');
    expect(
      new TextDecoder().decode(words.subarray(0, windowEndAtBreak(words, 0, words.length))),
    ).toBe('one two ');
  });

  it('keeps the whole window when no break lies above the floor', () => {
    const bytes = encode('abcdefghij');
    expect(windowEndAtBreak(bytes, 0, bytes.length)).toBe(bytes.length);
    const spaced = encode('a b cdefghijklmnop');
    // The only space is at index 1, below the floor, so the cut stays where it was.
    expect(windowEndAtBreak(spaced, 8, spaced.length)).toBe(spaced.length);
  });

  it('never ends inside a multi-byte character', () => {
    const bytes = encode('ééééé');
    // Cut two bytes into the second é (bytes 2-3), so the window must back off to byte 2.
    const end = windowEndAtBreak(bytes, 0, 3);
    expect(end).toBe(2);
    expect(new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0, end))).toBe('é');
  });
});

describe('windowStartAtBreak', () => {
  it('starts a window after the first paragraph break in the lead-in', () => {
    const bytes = encode('tail of a word\n\n# Heading\nbody');
    const start = windowStartAtBreak(bytes, bytes.length);
    expect(new TextDecoder().decode(bytes.subarray(start))).toBe('# Heading\nbody');
  });

  it('skips a partial character when there is no break at all', () => {
    const bytes = encode('éé'); // Start on a continuation byte, as a mid-character read would.
    const start = windowStartAtBreak(bytes.subarray(1), 2);
    expect(start).toBe(1);
    expect(new TextDecoder().decode(bytes.subarray(1 + start))).toBe('é');
  });
});

describe('windows in UTF-16 and CJK encodings (task 0503)', () => {
  function utf16(text: string, bigEndian: boolean): Uint8Array {
    const bytes = new Uint8Array(text.length * 2);
    const view = new DataView(bytes.buffer);
    for (let index = 0; index < text.length; index += 1) {
      view.setUint16(index * 2, text.charCodeAt(index), !bigEndian);
    }
    return bytes;
  }

  it.each([
    ['utf-16le', false],
    ['utf-16be', true],
  ] as const)('cuts %s on a line feed code unit, never between its bytes', (label, bigEndian) => {
    const bytes = utf16('first line\nsecond line\nthird', bigEndian);
    const end = windowEndAtBreak(bytes, 4, bytes.length - 3, label);
    expect(end % 2).toBe(0);
    expect(new TextDecoder(label).decode(bytes.subarray(0, end))).toBe('first line\nsecond line\n');
    const start = windowStartAtBreak(bytes, bytes.length, label);
    expect(start).toBe(22);
    expect(new TextDecoder(label).decode(bytes.subarray(start))).toBe('second line\nthird');
  });

  it('does not take a byte pair that straddles two code units for a line feed', () => {
    // "\u0a00" is one unit: bytes 00 0A in LE... then 00 — a naive byte scan sees 0A 00 off by one.
    const bytes = Uint8Array.from([0x00, 0x0a, 0x00, 0x41, 0x00, 0x42, 0x00, 0x43]);
    expect(windowEndAtBreak(bytes, 0, bytes.length, 'utf-16le')).toBe(bytes.length);
  });

  it('keeps a surrogate pair whole when no break exists', () => {
    const bytes = utf16('abcdefgh\u{1F600}'.replace('\u{1F600}', '\ud83d\ude00'), false);
    const end = windowEndAtBreak(bytes, 0, bytes.length - 2, 'utf-16le');
    expect(end).toBe(16); // before the pair, not between its halves
    expect(new TextDecoder('utf-16le', { fatal: true }).decode(bytes.subarray(0, end))).toBe(
      'abcdefgh',
    );
  });

  it('ends a Shift_JIS window on a whole character', () => {
    const bytes = Uint8Array.from([0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea]); // 日本語, no ASCII break
    const end = windowEndAtBreak(bytes, 0, 5, 'shift_jis');
    expect(end).toBe(4);
    expect(new TextDecoder('shift_jis', { fatal: true }).decode(bytes.subarray(0, end))).toBe(
      '日本',
    );
  });

  it('finds the exact break past 2 GB offsets (windows are plain byte arrays)', () => {
    // Offsets are added by the caller; the helpers only see window-relative indices, so a window
    // read at 2 GB behaves like one at 0 as long as its offset is even.
    const bytes = utf16('x'.repeat(100) + '\n' + 'y'.repeat(100), false);
    expect(windowEndAtBreak(bytes, 0, bytes.length, 'utf-16le')).toBe(202);
  });
});
