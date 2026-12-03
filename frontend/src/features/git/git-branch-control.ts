import m, { type FactoryComponent } from 'mithril';

import { closeAllMenus, registerMenus } from '../../components/menu-coordinator';
import { gitBranchIcon } from '../../components/tabler-icons';
import { t } from '../../i18n';
import type { GitRepositoryState } from '../../models';

/** Which direction a git sync runs. */
export type GitSyncDirection = 'pull' | 'push';

export interface GitBranchControlAttrs {
  readonly repository: GitRepositoryState;
  /** Switches to a local branch other than the current one. */
  readonly onSwitchBranch: (branch: string) => void;
  /** Starts a pull or push as an operation. */
  readonly onSync: (direction: GitSyncDirection) => void;
}

/**
 * The status bar's git control (task 0331): the current branch with how far it is from its
 * upstream, and a menu to switch branches or pull and push. Hidden by its caller outside a
 * working tree. Pull and push run as operations, so progress and failures show in the operation
 * centre; this component only starts them.
 */
export const GitBranchControl: FactoryComponent<GitBranchControlAttrs> = () => {
  let open = false;
  const owner = {};
  const unregister = registerMenus(owner, () => {
    open = false;
  });
  return {
    onremove: () => {
      unregister();
    },
    view: ({ attrs }) => {
      const { repository } = attrs;
      const currentBranch = repository.branch ?? undefined;
      const branchLabel = currentBranch ?? t('git', 'detached');
      const canSync = currentBranch !== undefined;
      const close = (): void => {
        open = false;
      };
      return m('.fm-git-branch', [
        m(
          'button.fm-git-branch-button',
          {
            type: 'button',
            title: repository.hasUpstream
              ? t('git', 'aheadBehind', { ahead: repository.ahead, behind: repository.behind })
              : t('git', 'noUpstream'),
            'aria-label': t('git', 'branchButton', { branch: branchLabel }),
            'aria-haspopup': 'menu',
            'aria-expanded': String(open),
            onclick: () => {
              const opening = !open;
              if (opening) closeAllMenus();
              open = opening;
              m.redraw();
            },
          },
          [
            gitBranchIcon({ size: 14 }),
            m('span.fm-git-branch-name', branchLabel),
            repository.ahead > 0
              ? m('span.fm-git-branch-ahead', `↑${repository.ahead}`)
              : undefined,
            repository.behind > 0
              ? m('span.fm-git-branch-behind', `↓${repository.behind}`)
              : undefined,
          ],
        ),
        open
          ? [
              m('.fm-view-mode-menu-backdrop', { onclick: close }),
              m(
                '.fm-view-mode-menu.fm-git-branch-menu',
                { role: 'menu', 'aria-label': t('git', 'branches') },
                [
                  repository.branches.map((branch) =>
                    m(
                      'button.fm-view-mode-menu-item',
                      {
                        key: `branch-${branch}`,
                        type: 'button',
                        role: 'menuitemradio',
                        'aria-checked': String(branch === currentBranch),
                        onclick: () => {
                          close();
                          if (branch !== currentBranch) attrs.onSwitchBranch(branch);
                        },
                      },
                      branch,
                    ),
                  ),
                  m('.fm-git-branch-separator', { role: 'separator' }),
                  (['pull', 'push'] as const).map((direction) =>
                    m(
                      'button.fm-view-mode-menu-item',
                      {
                        key: direction,
                        type: 'button',
                        role: 'menuitem',
                        disabled: !canSync || !repository.hasUpstream,
                        title: repository.hasUpstream ? undefined : t('git', 'noUpstream'),
                        onclick: () => {
                          close();
                          attrs.onSync(direction);
                        },
                      },
                      t('git', direction),
                    ),
                  ),
                ],
              ),
            ]
          : undefined,
      ]);
    },
  };
};
