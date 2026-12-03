import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { GitRepositoryState } from '../../models';
import { GitBranchControl, type GitBranchControlAttrs } from './git-branch-control';

let root: HTMLElement;

const repository = (overrides: Partial<GitRepositoryState> = {}): GitRepositoryState => ({
  branch: 'main',
  branches: ['feature-x', 'main'],
  ahead: 0,
  behind: 0,
  hasUpstream: true,
  ...overrides,
});

function mount(attrs: GitBranchControlAttrs): void {
  m.mount(root, { view: () => m(GitBranchControl, attrs) });
  m.redraw.sync();
}

const button = (): HTMLButtonElement => {
  const found = root.querySelector<HTMLButtonElement>('.fm-git-branch-button');
  if (found === null) throw new Error('branch button missing');
  return found;
};

function items(): HTMLButtonElement[] {
  return [...root.querySelectorAll<HTMLButtonElement>('.fm-git-branch-menu button')];
}

function open(): void {
  button().click();
  m.redraw.sync();
}

describe('GitBranchControl', () => {
  beforeEach(() => {
    root = document.createElement('div');
    document.body.append(root);
  });
  afterEach(() => {
    m.mount(root, null);
    root.remove();
  });

  it('shows the branch, and ahead/behind only when they are not zero', () => {
    mount({ repository: repository(), onSwitchBranch: vi.fn(), onSync: vi.fn() });
    expect(button().textContent).toContain('main');
    expect(root.querySelector('.fm-git-branch-ahead')).toBeNull();
    expect(root.querySelector('.fm-git-branch-behind')).toBeNull();
    mount({
      repository: repository({ ahead: 2, behind: 3 }),
      onSwitchBranch: vi.fn(),
      onSync: vi.fn(),
    });
    expect(root.querySelector('.fm-git-branch-ahead')?.textContent).toBe('↑2');
    expect(root.querySelector('.fm-git-branch-behind')?.textContent).toBe('↓3');
  });

  it('names a detached head instead of a branch', () => {
    mount({
      repository: repository({ branch: null }),
      onSwitchBranch: vi.fn(),
      onSync: vi.fn(),
    });
    expect(button().textContent).toContain('Detached HEAD');
  });

  it('lists the branches with the current one checked, and switches to another', () => {
    const onSwitchBranch = vi.fn();
    mount({ repository: repository(), onSwitchBranch, onSync: vi.fn() });
    expect(root.querySelector('.fm-git-branch-menu')).toBeNull();
    open();
    const branches = items().filter((item) => item.getAttribute('role') === 'menuitemradio');
    expect(branches.map((item) => item.textContent)).toEqual(['feature-x', 'main']);
    expect(branches.map((item) => item.getAttribute('aria-checked'))).toEqual(['false', 'true']);
    branches[0]?.click();
    expect(onSwitchBranch).toHaveBeenCalledWith('feature-x');
    m.redraw.sync();
    expect(root.querySelector('.fm-git-branch-menu')).toBeNull();
  });

  it('does not switch when the current branch is chosen', () => {
    const onSwitchBranch = vi.fn();
    mount({ repository: repository(), onSwitchBranch, onSync: vi.fn() });
    open();
    items()
      .find((item) => item.textContent === 'main')
      ?.click();
    expect(onSwitchBranch).not.toHaveBeenCalled();
  });

  it('starts a pull or a push from the menu', () => {
    const onSync = vi.fn();
    mount({ repository: repository(), onSwitchBranch: vi.fn(), onSync });
    open();
    items()
      .find((item) => item.textContent?.startsWith('Pull'))
      ?.click();
    expect(onSync).toHaveBeenLastCalledWith('pull');
    m.redraw.sync();
    open();
    items()
      .find((item) => item.textContent === 'Push')
      ?.click();
    expect(onSync).toHaveBeenLastCalledWith('push');
  });

  it('disables pull and push for a branch without an upstream', () => {
    const onSync = vi.fn();
    mount({
      repository: repository({ hasUpstream: false }),
      onSwitchBranch: vi.fn(),
      onSync,
    });
    open();
    const sync = items().filter((item) => item.getAttribute('role') === 'menuitem');
    expect(sync).toHaveLength(2);
    expect(sync.every((item) => item.disabled)).toBe(true);
  });

  it('closes when the backdrop is clicked', () => {
    mount({ repository: repository(), onSwitchBranch: vi.fn(), onSync: vi.fn() });
    open();
    root.querySelector<HTMLElement>('.fm-view-mode-menu-backdrop')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-git-branch-menu')).toBeNull();
  });
});
