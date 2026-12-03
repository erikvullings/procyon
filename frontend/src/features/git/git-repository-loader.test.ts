import { describe, expect, it, vi } from 'vitest';

import type { GitRepositoryResult, Location } from '../../models';
import { GitRepositoryLoader } from './git-repository-loader';

const local: Location = { providerId: 'local', uri: 'file:///project' };
const main: GitRepositoryResult = {
  repository: { branch: 'main', branches: ['main'], ahead: 0, behind: 0, hasUpstream: false },
};

function setup(results: GitRepositoryResult[]) {
  let clock = 0;
  const gitRepository = vi.fn(() => Promise.resolve(results.shift() ?? {}));
  const redraw = vi.fn();
  const loader = new GitRepositoryLoader({ gitRepository }, redraw, () => clock);
  return {
    loader,
    gitRepository,
    redraw,
    advance: (ms: number) => {
      clock += ms;
    },
  };
}

describe('GitRepositoryLoader', () => {
  it('loads on first use, redraws, and then answers from the cache', async () => {
    const { loader, gitRepository, redraw } = setup([main]);
    expect(loader.repository(local)).toBeUndefined();
    await vi.waitFor(() => expect(redraw).toHaveBeenCalledOnce());
    expect(loader.repository(local)?.branch).toBe('main');
    expect(gitRepository).toHaveBeenCalledOnce();
  });

  it('asks once while a load is in flight', async () => {
    const { loader, gitRepository, redraw } = setup([main]);
    loader.repository(local);
    loader.repository(local);
    await vi.waitFor(() => expect(redraw).toHaveBeenCalled());
    expect(gitRepository).toHaveBeenCalledOnce();
  });

  it('refreshes a stale value in the background and redraws only when it changed', async () => {
    const { loader, gitRepository, redraw, advance } = setup([main, main]);
    loader.repository(local);
    await vi.waitFor(() => expect(redraw).toHaveBeenCalledOnce());
    advance(10_000);
    expect(loader.repository(local)?.branch).toBe('main');
    await vi.waitFor(() => expect(gitRepository).toHaveBeenCalledTimes(2));
    await Promise.resolve();
    await Promise.resolve();
    expect(redraw).toHaveBeenCalledOnce();
  });

  it('forgets a folder that stopped being a working tree', async () => {
    const { loader, redraw, advance } = setup([main, {}]);
    loader.repository(local);
    await vi.waitFor(() => expect(redraw).toHaveBeenCalledTimes(1));
    advance(10_000);
    loader.repository(local);
    await vi.waitFor(() => expect(redraw).toHaveBeenCalledTimes(2));
    expect(loader.repository(local)).toBeUndefined();
  });

  it('never asks for a remote folder', () => {
    const { loader, gitRepository } = setup([main]);
    expect(loader.repository({ providerId: 'sftp', uri: 'sftp://host/x' })).toBeUndefined();
    expect(gitRepository).not.toHaveBeenCalled();
  });

  it('treats a failing lookup as "no repository"', async () => {
    const redraw = vi.fn();
    const loader = new GitRepositoryLoader(
      { gitRepository: () => Promise.reject(new Error('offline')) },
      redraw,
    );
    expect(loader.repository(local)).toBeUndefined();
    await vi.waitFor(() => expect(loader.repository(local)).toBeUndefined());
  });

  it('invalidate drops the cache and redraws so the next render reloads', async () => {
    const { loader, gitRepository, redraw } = setup([main, main]);
    loader.repository(local);
    await vi.waitFor(() => expect(redraw).toHaveBeenCalledOnce());
    loader.invalidate(local);
    expect(redraw).toHaveBeenCalledTimes(2);
    loader.repository(local);
    await vi.waitFor(() => expect(gitRepository).toHaveBeenCalledTimes(2));
  });
});
