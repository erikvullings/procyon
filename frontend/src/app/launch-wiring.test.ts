import { describe, expect, it, vi } from 'vitest';
import type { EntrySummary, LaunchReveal } from '../models';
import { consumeReveal, createLaunchWiring, type LaunchWiringDeps } from './launch-wiring';
import { tabKey } from './shell-helpers';

const entry = (id: string, name: string): EntrySummary =>
  ({ id, name, kind: 'file' }) as EntrySummary;

function deps(reveals: readonly LaunchReveal[]) {
  let opened: () => void = () => undefined;
  const reloaded = { id: 'w' };
  const value = {
    client: {
      subscribeLaunches: vi.fn(async (listener: () => void) => {
        opened = listener;
        return () => undefined;
      }),
      takeLaunchReveals: vi.fn(async () => reveals),
      getWorkspace: vi.fn(async () => reloaded),
    },
    workspaceId: () => 'w',
    applyWorkspace: vi.fn(),
    entriesOf: vi.fn((key: string) =>
      key === tabKey('p', 'loaded') ? [entry('1', 'a'), entry('2', 'b.txt')] : undefined,
    ),
    selections: new Map(),
    pending: new Map<string, string>(),
    redraw: vi.fn(),
  } as unknown as LaunchWiringDeps;
  return { value, open: () => opened(), reloaded };
}

describe('launch wiring', () => {
  it('puts the cursor on an entry that is already listed', async () => {
    const { value } = deps([{ paneId: 'p', tabId: 'loaded', name: 'b.txt' }]);

    await createLaunchWiring(value).takeReveals();

    expect(value.selections.get(tabKey('p', 'loaded'))).toEqual({
      selectedEntryIds: [],
      cursorEntryId: '2',
      anchorEntryId: '2',
    });
    expect(value.pending.size).toBe(0);
  });

  it('keeps a reveal until its folder is listed', async () => {
    const { value } = deps([{ paneId: 'p', tabId: 'new', name: 'b.txt' }]);
    const key = tabKey('p', 'new');

    await createLaunchWiring(value).takeReveals();

    expect(consumeReveal(value.pending, key, [])).toBe('b.txt');
    expect(consumeReveal(value.pending, key, [entry('2', 'b.txt')])).toBe('b.txt');
    expect(consumeReveal(value.pending, key, [entry('2', 'b.txt')])).toBeUndefined();
  });

  it('reloads the workspace when a launch opened tabs in it', async () => {
    const { value, open, reloaded } = deps([]);
    await createLaunchWiring(value).start();

    open();

    await vi.waitFor(() => expect(value.applyWorkspace).toHaveBeenCalledWith(reloaded));
  });
});
