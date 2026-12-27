import { describe, expect, it } from 'vitest';
import { contentChanges } from './content-changes';
import { prepareForSave } from './save-format';

describe('prepareForSave', () => {
  it('changes nothing without .editorconfig rules', () => {
    expect(prepareForSave('a  \nb', undefined)).toBe('a  \nb');
    expect(prepareForSave('a  \nb\n', { insertFinalNewline: false })).toBe('a  \nb\n');
  });

  it('trims trailing spaces and tabs and ends the file with a newline', () => {
    const rules = { trimTrailingWhitespace: true, insertFinalNewline: true };
    expect(prepareForSave(' a \t\n\tb  ', rules)).toBe(' a\n\tb\n');
    expect(prepareForSave('', rules)).toBe('');
  });
});

describe('contentChanges', () => {
  const apply = (before: string, after: string) =>
    [...contentChanges(before, after)]
      .reverse()
      .reduce((text, c) => text.slice(0, c.from) + c.insert + text.slice(c.to), before);

  it.each([
    ['a  \nbb \ncc', 'a\nbb\ncc\n'],
    ['', 'x'],
    ['one\ntwo', 'one\nand a half\ntwo'],
    ['aaaa', 'aa'],
    ['x\n', ''],
    ['😀 \n', '😁\n'],
  ])('turns %j into %j', (before, after) => expect(apply(before, after)).toBe(after));

  it('edits each trimmed line on its own', () => {
    expect(contentChanges('a \nb \n', 'a\nb\n')).toEqual([
      { from: 1, to: 2, insert: '' },
      { from: 4, to: 5, insert: '' },
    ]);
  });
});
