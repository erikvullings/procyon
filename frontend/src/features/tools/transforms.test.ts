import { describe, expect, it } from 'vitest';

import {
  base64Decode,
  base64Encode,
  formatJson,
  hashes,
  imageMimeOf,
  minifyJson,
  newUuid,
  parseTimestamp,
  urlDecode,
  urlEncode,
} from './transforms';

const bytes = (text: string): Uint8Array => new TextEncoder().encode(text);

describe('base64', () => {
  it('encodes text as UTF-8 and decodes it again', () => {
    expect(base64Encode(bytes('héllo'))).toBe('aMOpbGxv');
    expect(new TextDecoder().decode(base64Decode('aMOpbGxv'))).toBe('héllo');
  });

  it('accepts URL-safe input, line breaks, missing padding and data URLs', () => {
    expect([...base64Decode('-_8')]).toEqual([251, 255]);
    expect([...base64Decode('+/\n8=')]).toEqual([251, 255]);
    expect([...base64Decode('data:image/png;base64,+/8=')]).toEqual([251, 255]);
  });

  it('refuses what is not base64', () => {
    expect(() => base64Decode('not base64!')).toThrow();
  });

  it('recognises decoded images by their first bytes', () => {
    expect(imageMimeOf(Uint8Array.of(0x89, 0x50, 0x4e, 0x47, 13, 10))).toBe('image/png');
    expect(imageMimeOf(Uint8Array.of(0xff, 0xd8, 0xff, 0xe0))).toBe('image/jpeg');
    expect(imageMimeOf(bytes('GIF89a'))).toBe('image/gif');
    expect(imageMimeOf(bytes('RIFF0000WEBP'))).toBe('image/webp');
    expect(imageMimeOf(bytes('plain text'))).toBeUndefined();
  });
});

describe('URL encoding', () => {
  it('encodes and decodes a component', () => {
    expect(urlEncode('a b&c=d/é')).toBe('a%20b%26c%3Dd%2F%C3%A9');
    expect(urlDecode('a+b%26c')).toBe('a+b&c');
    expect(() => urlDecode('%E0%A4%A')).toThrow();
  });
});

describe('JSON', () => {
  it('formats and minifies', () => {
    expect(formatJson('{"a":[1,2]}')).toBe('{\n  "a": [\n    1,\n    2\n  ]\n}');
    expect(minifyJson('{ "a": [1, 2] }')).toBe('{"a":[1,2]}');
    expect(() => formatJson('{')).toThrow();
  });

  it('keeps numbers and strings exactly as written', () => {
    const text = '{"id":12345678901234567890,"x":1.50,"s":"a, {b}: \\"c","e":[],"o":{}}';
    expect(minifyJson(formatJson(text))).toBe(text);
    expect(formatJson('{"e":[],"o":{}}')).toBe('{\n  "e": [],\n  "o": {}\n}');
  });
});

describe('hashes', () => {
  it('computes SHA-1, SHA-256 and SHA-512', async () => {
    const result = await hashes(bytes('abc'));
    expect(result.map((hash) => hash.algorithm)).toEqual(['SHA-1', 'SHA-256', 'SHA-512']);
    expect(result[0]?.value).toBe('a9993e364706816aba3e25717850c26c9cd0d89d');
    expect(result[1]?.value).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    );
    expect(result[2]?.value).toHaveLength(128);
  });
});

describe('UUID', () => {
  it('is a random version 4 UUID', () => {
    const uuid = newUuid();
    expect(uuid).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/u);
    expect(newUuid()).not.toBe(uuid);
  });
});

describe('timestamps', () => {
  const expected = '2023-11-14T22:13:20.000Z';

  it('reads seconds, milliseconds and date texts', () => {
    expect(parseTimestamp('1700000000')?.toISOString()).toBe(expected);
    expect(parseTimestamp(' 1700000000000 ')?.toISOString()).toBe(expected);
    expect(parseTimestamp(expected)?.toISOString()).toBe(expected);
  });

  it('answers nothing for other text', () => {
    expect(parseTimestamp('tomorrow')).toBeUndefined();
    expect(parseTimestamp('')).toBeUndefined();
    expect(parseTimestamp('99999999999999999999')).toBeUndefined();
  });
});
