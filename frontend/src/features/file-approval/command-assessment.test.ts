import { describe, expect, it } from 'vitest';
import type { CommandEffects, ScriptEffects } from '../../models';
import { dangerText, effectLines, sandboxText } from './command-assessment';

const quiet: CommandEffects = {
  readable: true,
  programs: [],
  writes: [],
  deletes: [],
  network: false,
  privilege: false,
  scripts: [],
};

const script = (flags: Partial<ScriptEffects>): ScriptEffects => ({
  language: 'python',
  lines: 3,
  known: true,
  writes: false,
  deletes: false,
  network: false,
  subprocess: false,
  dynamicCode: false,
  outsideFolder: false,
  modules: [],
  readOnly: false,
  ...flags,
});

describe('effect lines', () => {
  it('words each kind of effect the backend found', () => {
    const lines = effectLines({
      ...quiet,
      programs: ['git', 'rm'],
      deletes: ['build', 'dist'],
      writes: ['out/'],
      network: true,
      privilege: true,
    });
    expect(lines).toEqual([
      'Runs: git, rm',
      expect.stringMatching(/other user|privilege|administrator/i),
      'Deletes: build, dist',
      'Writes: out/',
      'Uses the network',
    ]);
  });

  it('says so when the backend could not read the line, and when nothing happens', () => {
    expect(effectLines({ ...quiet, readable: false })).toHaveLength(1);
    expect(effectLines({ ...quiet, programs: ['ls'] })).toHaveLength(2);
  });

  it('takes a script as read-only only on the backend verdict, never from its flags', () => {
    // No flag is set, yet the backend did not call it read-only: the UI lists no effects of it.
    const [only] = effectLines({
      ...quiet,
      scripts: [script({ path: 'a.py', readOnly: false, known: false })],
    });
    expect(only).toContain('a.py');
    expect(only).not.toMatch(/only reads/i);

    const [reading] = effectLines({
      ...quiet,
      scripts: [script({ path: 'a.py', readOnly: true })],
    });
    expect(reading).toMatch(/only reads/i);
  });

  it('lists what a script that does more would do', () => {
    const [line] = effectLines({
      ...quiet,
      scripts: [
        script({
          path: 'clean.py',
          deletes: true,
          network: true,
          modules: ['torch'],
        }),
      ],
    });
    expect(line).toContain('clean.py');
    expect(line).toContain('torch');
  });
});

describe('danger text', () => {
  it('has words for every kind the backend sends', () => {
    for (const kind of [
      'home',
      'system',
      'workingFolder',
      'unresolved',
      'disk',
      'privilege',
      'power',
      'remoteScript',
      'forkBomb',
      'unparsed',
    ] as const) {
      expect(dangerText(kind).length).toBeGreaterThan(3);
    }
  });
});

describe('the sandbox line', () => {
  it('says whether a command runs in the sandbox, and nothing where that is no question', () => {
    expect(sandboxText(true)).toContain('sandbox');
    expect(sandboxText(false)).toBe('Runs as you, without a sandbox.');
    expect(sandboxText(undefined)).toBeUndefined();
    expect(sandboxText(null)).toBeUndefined();
  });
});
