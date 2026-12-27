import { beforeAll, describe, expect, it } from 'vitest';
import { loadLanguage } from './editor-language';
import { highlightLine } from './line-highlight';

beforeAll(async () => {
  await Promise.all([loadLanguage('javascript'), loadLanguage('rust')]);
});

describe('highlightLine', () => {
  it('tokenizes a line and keeps its text', () => {
    const spans = highlightLine('const x = "a"; // b', 'javascript');
    expect(spans.map((span) => span.text).join('')).toBe('const x = "a"; // b');
    expect(spans.find((span) => span.text === 'const')?.token).toBe('keyword');
    expect(spans.find((span) => span.text === '"a"')?.token).toBe('string');
    expect(spans.find((span) => span.text === '// b')?.token).toBe('comment');
  });

  it('highlights Rust', () => {
    expect(highlightLine('fn main() {}', 'rust')[0]).toEqual({ text: 'fn', token: 'keyword' });
  });

  it('leaves plain text and very long lines alone', () => {
    expect(highlightLine('const', 'text')).toEqual([{ text: 'const' }]);
    const long = `const ${'a'.repeat(3000)}`;
    expect(highlightLine(long, 'javascript')).toEqual([{ text: long }]);
  });
});
