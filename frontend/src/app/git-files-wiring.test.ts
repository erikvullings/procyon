import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  GIT_COMMIT_ACTION_ID,
  GIT_COMPARE_HEAD_ACTION_ID,
  GIT_DISCARD_ACTION_ID,
  GIT_HISTORY_ACTION_ID,
  GIT_STAGE_ACTION_ID,
  type GitRequest,
} from '../features/git/git-actions';
import type { EntrySummary, Location } from '../models';
import { createGitFilesWiring } from './git-files-wiring';

const toast = vi.hoisted(() => vi.fn());
vi.mock('mithril-materialized', () => ({ toast }));

const folder: Location = { providerId: 'local', uri: 'file:///project' };
const file: Location = { providerId: 'local', uri: 'file:///project/a.txt' };
const entry = { id: '1', name: 'a.txt', location: file, kind: 'file' } as EntrySummary;

function setup() {
  let request: GitRequest | undefined;
  const sides = {
    left: { location: folder, name: 'HEAD: a.txt' },
    right: { location: file, name: 'a.txt' },
  };
  const client = {
    gitFileDiff: vi.fn(() => Promise.resolve(sides)),
    gitStage: vi.fn(() => Promise.resolve()),
    gitDiscard: vi.fn(() => Promise.resolve()),
  };
  const compare = vi.fn();
  const refresh = vi.fn();
  const commit = vi.fn(() => Promise.resolve());
  const wiring = createGitFilesWiring({
    client: () => client as never,
    activePaneId: () => 'pane-1',
    selectedEntries: () => [entry],
    paneFolder: () => folder,
    request: () => request,
    setRequest: (next) => {
      request = next;
    },
    compare,
    refresh,
    commit,
  });
  return { wiring, client, compare, refresh, commit, sides, request: () => request };
}

describe('git files wiring', () => {
  beforeEach(() => toast.mockClear());

  it('compares with HEAD on the left', async () => {
    const { wiring, client, compare, sides } = setup();
    expect(wiring.run(GIT_COMPARE_HEAD_ACTION_ID, undefined)).toBe(true);
    await vi.waitFor(() =>
      expect(compare).toHaveBeenCalledWith({
        left: { ...sides.left, readOnly: true },
        right: sides.right,
      }),
    );
    expect(client.gitFileDiff).toHaveBeenCalledWith({ location: file });
  });

  it('stages the selection and lists the pane again', async () => {
    const { wiring, client, refresh } = setup();
    wiring.run(GIT_STAGE_ACTION_ID, undefined);
    await vi.waitFor(() => expect(refresh).toHaveBeenCalledWith('pane-1', folder));
    expect(client.gitStage).toHaveBeenCalledWith({ locations: [file], staged: true });
  });

  it('discards only after the confirmation', async () => {
    const { wiring, client, refresh, request } = setup();
    wiring.run(GIT_DISCARD_ACTION_ID, undefined);
    expect(request()).toMatchObject({ type: 'discard', name: 'a.txt' });
    expect(client.gitDiscard).not.toHaveBeenCalled();
    await wiring.confirmDiscard();
    expect(client.gitDiscard).toHaveBeenCalledWith({ location: file });
    expect(refresh).toHaveBeenCalledWith('pane-1', folder);
    expect(request()).toBeUndefined();
  });

  it('says why a discard was refused and changes nothing', async () => {
    const { wiring, client, refresh } = setup();
    client.gitDiscard.mockRejectedValue(new Error('no trash here'));
    wiring.run(GIT_DISCARD_ACTION_ID, undefined);
    await wiring.confirmDiscard();
    expect(String(toast.mock.calls[0]?.[0].html)).toContain('no trash here');
    expect(refresh).not.toHaveBeenCalled();
  });

  it('commits from the folder of the pane', async () => {
    const { wiring, commit } = setup();
    wiring.run(GIT_COMMIT_ACTION_ID, undefined);
    await wiring.commit('message', true);
    expect(commit).toHaveBeenCalledWith('pane-1', folder, 'message', true);
  });

  it('opens a commit of the history as a diff', async () => {
    const { wiring, client, compare } = setup();
    wiring.run(GIT_HISTORY_ACTION_ID, undefined);
    await wiring.showCommit({
      commitId: 'abc',
      path: 'a.txt',
      previousPath: 'old.txt',
    } as never);
    expect(client.gitFileDiff).toHaveBeenCalledWith({
      location: file,
      commit: { commitId: 'abc', path: 'a.txt', previousPath: 'old.txt' },
    });
    expect(compare).toHaveBeenCalledWith({
      left: expect.objectContaining({ readOnly: true }),
      right: expect.objectContaining({ readOnly: true }),
    });
  });

  it('leaves other actions alone', () => {
    expect(setup().wiring.run('client.compareFiles', undefined)).toBe(false);
  });
});
