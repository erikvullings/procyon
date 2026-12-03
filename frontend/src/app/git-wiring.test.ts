import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { Location, Operation } from '../models';
import { createGitWiring } from './git-wiring';

const toast = vi.hoisted(() => vi.fn());
vi.mock('mithril-materialized', () => ({ toast }));

const location: Location = { providerId: 'local', uri: 'file:///project' };

function setup(overrides: {
  switchGitBranch?: () => Promise<{ switched: boolean; conflicts: string[] }>;
  startOperation?: () => Promise<Operation>;
}) {
  let operations: Operation[] = [];
  const invalidate = vi.fn();
  const reloadPane = vi.fn();
  const client = {
    switchGitBranch:
      overrides.switchGitBranch ?? (() => Promise.resolve({ switched: true, conflicts: [] })),
    startOperation: vi.fn(
      overrides.startOperation ??
        (() => Promise.resolve({ id: 'op-1', state: 'running' } as Operation)),
    ),
  };
  const wiring = createGitWiring({
    client: () => client as never,
    loader: () => ({ invalidate }) as never,
    operations: () => operations,
    reloadPane,
  });
  return {
    wiring,
    client,
    invalidate,
    reloadPane,
    setOperations: (next: Operation[]) => {
      operations = next;
    },
  };
}

describe('git wiring', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    toast.mockClear();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('refreshes the git state and the pane after a branch switch', async () => {
    const { wiring, invalidate, reloadPane } = setup({});
    await wiring.switchBranch('pane-1', location, 'other');
    expect(invalidate).toHaveBeenCalledWith(location);
    expect(reloadPane).toHaveBeenCalledWith('pane-1');
    expect(toast).not.toHaveBeenCalled();
  });

  it('says which files block a refused switch and changes nothing', async () => {
    const { wiring, invalidate, reloadPane } = setup({
      switchGitBranch: () => Promise.resolve({ switched: false, conflicts: ['a.txt', 'b.txt'] }),
    });
    await wiring.switchBranch('pane-1', location, 'other');
    expect(toast).toHaveBeenCalledOnce();
    expect(String(toast.mock.calls[0]?.[0].html)).toContain('a.txt, b.txt');
    expect(invalidate).not.toHaveBeenCalled();
    expect(reloadPane).not.toHaveBeenCalled();
  });

  it('reports a failed switch', async () => {
    const { wiring } = setup({ switchGitBranch: () => Promise.reject(new Error('boom')) });
    await wiring.switchBranch('pane-1', location, 'other');
    expect(String(toast.mock.calls[0]?.[0].html)).toContain('boom');
  });

  it('starts a pull as an operation on the folder and refreshes when it finishes', async () => {
    const { wiring, client, invalidate, reloadPane, setOperations } = setup({});
    await wiring.sync('pane-1', location, 'pull');
    expect(client.startOperation).toHaveBeenCalledWith({
      type: 'gitPull',
      sources: [location],
      conflictPolicy: 'ask',
    });
    setOperations([{ id: 'op-1', state: 'running' } as Operation]);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(invalidate).not.toHaveBeenCalled();
    setOperations([{ id: 'op-1', state: 'completed' } as Operation]);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(invalidate).toHaveBeenCalledWith(location);
    expect(reloadPane).toHaveBeenCalledWith('pane-1');
  });

  it('starts a push with the push kind', async () => {
    const { wiring, client } = setup({});
    await wiring.sync('pane-1', location, 'push');
    expect(client.startOperation).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'gitPush' }),
    );
  });

  it('reports an operation that could not be started', async () => {
    const { wiring, invalidate } = setup({
      startOperation: () => Promise.reject(new Error('no repo')),
    });
    await wiring.sync('pane-1', location, 'push');
    expect(String(toast.mock.calls[0]?.[0].html)).toContain('no repo');
    expect(invalidate).not.toHaveBeenCalled();
  });
});
