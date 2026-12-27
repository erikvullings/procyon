import { describe, expect, it } from 'vitest';
import { detectIndentation, resolveIndentation } from './indentation';

describe('detectIndentation', () => {
  it.each([
    ['a:\n  b:\n    c\n  d\n', { useTabs: false, width: 2 }],
    ['def f():\n    if x:\n        y\n    z\n', { useTabs: false, width: 4 }],
    ['a\n        b\n                c\n', { useTabs: false, width: 8 }],
    ['a\n\tb\n\t\tc\n', { useTabs: true }],
    ['/**\n * doc\n */\nfn() {\n    x\n}\n', { useTabs: false, width: 4 }],
  ])('reads %j', (content, expected) => expect(detectIndentation(content)).toEqual(expected));

  it('says nothing about an unindented file', () => {
    expect(detectIndentation('a\nb\n')).toBeUndefined();
  });

  it('only looks at the first thousand lines', () => {
    expect(detectIndentation(`${'a\n'.repeat(1000)}\tb\n`)).toBeUndefined();
  });
});

describe('resolveIndentation', () => {
  it('defaults to two spaces and four-column tabs', () => {
    expect(resolveIndentation('')).toEqual({ useTabs: false, width: 2, tabWidth: 4 });
  });

  it('lets .editorconfig override what the file shows', () => {
    expect(resolveIndentation('a\n\tb\n', { indentStyle: 'space', indentSize: 2 })).toEqual({
      useTabs: false,
      width: 2,
      tabWidth: 2,
    });
    expect(resolveIndentation('a\n  b\n', { indentStyle: 'tab', tabWidth: 8 })).toEqual({
      useTabs: true,
      width: 8,
      tabWidth: 8,
    });
  });
});
