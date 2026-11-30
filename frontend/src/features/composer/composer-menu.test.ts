import { describe, expect, it } from 'vitest';
import {
  applyEntry,
  type MenuEntry,
  matchingEntries,
  movedIndex,
  triggerAt,
} from './composer-menu';

const entries: MenuEntry[] = [
  { kind: 'command', name: 'new', label: 'New chat' },
  { kind: 'skill', name: 'release', label: 'Cut a release' },
  { kind: 'file', name: 'src/main.ts', label: '' },
  { kind: 'file', name: 'docs/', label: '' },
];

describe('composer menu', () => {
  it('opens on a slash at the start and on an at-sign anywhere', () => {
    expect(triggerAt('/re', 3)).toEqual({ kind: 'slash', start: 0, query: 're' });
    expect(triggerAt('/re x', 5)).toBeUndefined();
    expect(triggerAt('look at @ma', 11)).toEqual({ kind: 'mention', start: 8, query: 'ma' });
    expect(triggerAt('a@b', 3)).toBeUndefined();
  });

  it('offers commands and skills for a slash, and files for an at-sign', () => {
    const slash = triggerAt('/', 1);
    expect(slash && matchingEntries(slash, entries).map((entry) => entry.name)).toEqual([
      'new',
      'release',
    ]);
    const mention = triggerAt('@', 1);
    expect(mention && matchingEntries(mention, entries).map((entry) => entry.name)).toEqual([
      'src/main.ts',
      'docs/',
    ]);
  });

  it('matches a file by the start of its name', () => {
    const trigger = triggerAt('@main', 5);
    expect(trigger && matchingEntries(trigger, entries).map((entry) => entry.name)).toEqual([
      'src/main.ts',
    ]);
  });

  it('replaces the trigger with the chosen entry', () => {
    const trigger = triggerAt('/re', 3);
    const skill = entries[1];
    expect(trigger && skill && applyEntry('/re', 3, trigger, skill)).toEqual({
      text: '/release ',
      caret: 9,
    });
    const mention = triggerAt('see @ma', 7);
    const file = entries[2];
    expect(mention && file && applyEntry('see @ma', 7, mention, file)).toEqual({
      text: 'see @src/main.ts ',
      caret: 17,
    });
    const folder = entries[3];
    expect(mention && folder && applyEntry('see @ma', 7, mention, folder).text).toBe('see @docs/');
  });

  it('wraps the highlight around the list', () => {
    expect(movedIndex(0, 3, -1)).toBe(2);
    expect(movedIndex(2, 3, 1)).toBe(0);
    expect(movedIndex(5, 2, 1)).toBe(0);
  });
});
