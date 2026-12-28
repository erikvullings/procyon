import { toast } from 'mithril-materialized';

import type { FileManagerClient } from '../api/client/file-manager-client';
import type { GitSyncDirection } from '../features/git/git-branch-control';
import type { GitRepositoryLoader } from '../features/git/git-repository-loader';
import { errorText, t } from '../i18n';
import type { Location, Operation, PaneId } from '../models';

/** How often a started pull or push is checked for completion. */
const WATCH_INTERVAL_MS = 500;
/** A pull or push is not followed beyond this; the next render refreshes the state anyway. */
const WATCH_LIMIT_MS = 10 * 60 * 1000;

const FINISHED: ReadonlySet<Operation['state']> = new Set([
  'cancelled',
  'completed',
  'completedWithWarnings',
  'failed',
  'interrupted',
]);

export interface GitWiringDeps {
  readonly client: () => FileManagerClient;
  readonly loader: () => GitRepositoryLoader;
  readonly operations: () => readonly Operation[];
  /** Lists the pane's folder again, so the file rows follow a branch switch or pull. */
  readonly reloadPane: (paneId: PaneId) => void;
}

export interface GitWiring {
  switchBranch(paneId: PaneId, location: Location, branch: string): Promise<void>;
  sync(paneId: PaneId, location: Location, direction: GitSyncDirection): Promise<void>;
  /** Commits what is staged, as an operation that runs the repository's hooks (task 0526). */
  commit(paneId: PaneId, location: Location, message: string, amend: boolean): Promise<void>;
}

/** The status bar's git actions (task 0331): branch switching is an immediate call (refused
 * with a message when local changes would be lost); pull and push are operations. */
export function createGitWiring(deps: GitWiringDeps): GitWiring {
  function refreshAfter(paneId: PaneId, location: Location): void {
    deps.loader().invalidate(location);
    deps.reloadPane(paneId);
  }

  function watch(paneId: PaneId, location: Location, operationId: string): void {
    const startedAt = Date.now();
    const timer = setInterval(() => {
      const operation = deps.operations().find((candidate) => candidate.id === operationId);
      const expired = Date.now() - startedAt > WATCH_LIMIT_MS;
      if (operation !== undefined && !FINISHED.has(operation.state) && !expired) return;
      clearInterval(timer);
      refreshAfter(paneId, location);
    }, WATCH_INTERVAL_MS);
  }

  return {
    async commit(paneId, location, message, amend) {
      try {
        const operation = await deps.client().startOperation({
          type: 'gitCommit',
          sources: [location],
          conflictPolicy: 'ask',
          gitCommit: { message, amend },
        });
        watch(paneId, location, operation.id);
      } catch (error) {
        toast({ html: t('gitFiles', 'failed', { error: errorText(error) }) });
      }
    },

    async switchBranch(paneId, location, branch) {
      try {
        const result = await deps.client().switchGitBranch({ location, branch });
        if (!result.switched) {
          toast({
            html: t('git', 'switchRefused', { branch, files: result.conflicts.join(', ') }),
          });
          return;
        }
        refreshAfter(paneId, location);
      } catch (error) {
        toast({ html: t('git', 'switchFailed', { branch, error: errorText(error) }) });
      }
    },

    async sync(paneId, location, direction) {
      try {
        const operation = await deps.client().startOperation({
          type: direction === 'pull' ? 'gitPull' : 'gitPush',
          sources: [location],
          conflictPolicy: 'ask',
        });
        watch(paneId, location, operation.id);
      } catch (error) {
        toast({
          html: t('git', 'syncStartFailed', { action: direction, error: errorText(error) }),
        });
      }
    },
  };
}
