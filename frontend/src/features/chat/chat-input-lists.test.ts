import { describe, expect, it } from 'vitest';
import {
  continueList,
  convertTypedBullet,
  draftToMarkdown,
  markdownToDraft,
} from './chat-input-lists';

describe('chat composer lists', () => {
  it('turns a dash at the start of a line into a bullet, with the caret after it', () => {
    expect(convertTypedBullet('- ', 2)).toEqual({ text: '• ', caret: 2 });
    expect(convertTypedBullet('one\n- ', 6)).toEqual({ text: 'one\n• ', caret: 6 });
  });

  it('leaves text alone when the dash is not a list marker', () => {
    expect(convertTypedBullet('a - b', 5)).toBeUndefined();
    expect(convertTypedBullet('-', 1)).toBeUndefined();
  });

  it('continues a bullet list on Enter and ends it on an empty item', () => {
    const next = continueList('• one', 5);
    expect(next).toEqual({ text: '• one\n• ', caret: 8 });
    expect(continueList('• one\n• ', 8)).toEqual({ text: '• one\n', caret: 6 });
  });

  it('numbers an ordered list as it continues', () => {
    expect(continueList('1. first', 8)).toEqual({ text: '1. first\n2. ', caret: 12 });
  });

  it('is not a list item when the line has no marker', () => {
    expect(continueList('plain', 5)).toBeUndefined();
  });

  it('converts bullets for sending and back for editing', () => {
    expect(draftToMarkdown('intro\n• a\n• b')).toBe('intro\n- a\n- b');
    expect(markdownToDraft('intro\n- a\n* b')).toBe('intro\n• a\n• b');
  });
});
