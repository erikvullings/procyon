import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { setTicked } from '../../components/tick-box.test-support';
import type { Location } from '../../models';
import type { GitRequest } from './git-actions';
import { GitFileDialog, type GitFileDialogAttrs } from './git-file-dialog';

const location: Location = { providerId: 'local', uri: 'file:///project/a.txt' };
let root: HTMLElement | undefined;

afterEach(() => {
  if (root !== undefined) m.mount(root, null);
  document.body.innerHTML = '';
});

function open(request: GitRequest, staged = ['a.txt']) {
  const attrs: GitFileDialogAttrs = {
    request,
    client: {
      gitStaged: vi.fn(() =>
        Promise.resolve({
          root: location,
          branch: 'main',
          files: staged.map((path) => ({ path, kind: 'modified' as const })),
          headMessage: 'previous message',
        }),
      ),
      gitFileHistory: vi.fn(() =>
        Promise.resolve({
          commits: [
            {
              commitId: 'abc',
              shortId: 'abc1234',
              authorName: 'Ada',
              authorEmail: 'ada@example.com',
              committedAt: '2026-01-15T09:30:00Z',
              summary: 'Change it',
              path: 'a.txt',
            },
          ],
        }),
      ),
    },
    onDiscard: vi.fn(),
    onCommit: vi.fn(),
    onShowCommit: vi.fn(),
    onClose: vi.fn(),
  };
  root = document.body.appendChild(document.createElement('div'));
  m.mount(root, { view: () => m(GitFileDialog, attrs) });
  return attrs;
}

const button = (label: string): HTMLButtonElement => {
  const found = [...document.querySelectorAll('button')].find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  if (found === undefined) throw new Error(`no button "${label}"`);
  return found;
};

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

describe('git file dialog', () => {
  it('names the file before discarding its changes', async () => {
    const attrs = open({ type: 'discard', paneId: 'p', location, name: 'a.txt' });
    await settle();
    expect(document.body.textContent).toContain('a.txt');
    expect(attrs.onDiscard).not.toHaveBeenCalled();
    button('Discard changes').click();
    expect(attrs.onDiscard).toHaveBeenCalledOnce();
  });

  it('commits the staged files with the typed message', async () => {
    const attrs = open({ type: 'commit', paneId: 'p', location });
    await settle();
    expect(document.body.textContent).toContain('a.txt');
    expect(button('Commit').disabled).toBe(true);
    const message = document.querySelector('textarea') as HTMLTextAreaElement;
    message.value = 'my change';
    message.dispatchEvent(new Event('input'));
    m.redraw.sync();
    button('Commit').click();
    expect(attrs.onCommit).toHaveBeenCalledWith('my change', false);
  });

  it('starts an amend from the last message, with nothing staged too', async () => {
    const attrs = open({ type: 'commit', paneId: 'p', location }, []);
    await settle();
    setTicked(document.querySelector('.fm-git-commit .fm-tick-row'), true);
    m.redraw.sync();
    expect((document.querySelector('textarea') as HTMLTextAreaElement).value).toBe(
      'previous message',
    );
    button('Commit').click();
    expect(attrs.onCommit).toHaveBeenCalledWith('previous message', true);
  });

  it('lists the commits of a file and opens one as a diff', async () => {
    const attrs = open({ type: 'history', paneId: 'p', location, name: 'a.txt' });
    await settle();
    expect(document.body.textContent).toContain('Change it');
    button('Show changes').click();
    expect(attrs.onShowCommit).toHaveBeenCalledWith(expect.objectContaining({ commitId: 'abc' }));
  });
});
