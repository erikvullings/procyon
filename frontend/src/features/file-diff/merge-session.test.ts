import { describe, expect, it, vi } from 'vitest';
import type { Location } from '../../models';
import { createMergeSession } from './merge-session';

const location = (name: string): Location => ({ providerId: 'local', uri: `mock:///${name}` });

async function open(files: Record<string, string>) {
  const session = createMergeSession(
    {
      loadEditableFile: vi.fn(async ({ location: { uri } }: { location: Location }) => ({
        content: files[uri] ?? '',
        revision: 'r1',
        size: 1,
        encoding: 'utf-8',
        lineEnding: 'lf' as const,
        byteOrderMark: false,
      })),
      saveEditableFile: vi.fn(),
    },
    {
      left: { location: location('a'), name: 'a' },
      right: { location: location('b'), name: 'b' },
    },
    () => {},
  );
  await vi.waitFor(() => expect(session.hunks().length).toBeGreaterThan(0));
  return session;
}

const files = { 'mock:///a': '1\nsame\n3\nsame\n5\n', 'mock:///b': 'one\nsame\n3\nsame\nfive\n' };

describe('merge session', () => {
  it('never changes a read-only side', async () => {
    const session = createMergeSession(
      {
        loadEditableFile: vi.fn(async ({ location: { uri } }: { location: Location }) => ({
          content: files[uri as keyof typeof files],
          revision: 'r1',
          size: 1,
          encoding: 'utf-8',
          lineEnding: 'lf' as const,
          byteOrderMark: false,
        })),
        saveEditableFile: vi.fn(),
      },
      {
        left: { location: location('a'), name: 'a', readOnly: true },
        right: { location: location('b'), name: 'b' },
      },
      () => {},
    );
    await vi.waitFor(() => expect(session.hunks().length).toBeGreaterThan(0));
    const before = session.hunks().length;
    session.go(1);
    session.copy('left');
    expect(session.hunks()).toHaveLength(before);
    expect(session.dirty).toBe(false);
    expect(session.readOnly('left')).toBe(true);
    session.copy('right');
    expect(session.hunks()).toHaveLength(before - 1);
    session.dispose();
  });

  it('reveals the hunk that becomes current after a copy', async () => {
    const session = await open(files);
    session.go(1);
    expect(session.takeReveal()).toBe(0);
    session.copy('right');
    expect(session.hunks()).toHaveLength(1);
    expect(session.current()).toBe(0);
    expect(session.takeReveal()).toBe(0);
    session.copy('right');
    expect(session.takeReveal()).toBeUndefined();
    session.dispose();
  });

  it('keeps its changes while the comparison options stay the same', async () => {
    const session = await open(files);
    session.setOptions({ ignoreWhitespace: false, ignoreCase: false });
    const hunks = session.hunks();
    session.setOptions({ ignoreWhitespace: false, ignoreCase: false });
    expect(session.hunks()).toBe(hunks);
    session.setOptions({ ignoreWhitespace: true, ignoreCase: false });
    expect(session.hunks()).not.toBe(hunks);
    session.dispose();
  });
});
