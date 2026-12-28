/**
 * Git actions on the files of a pane (task 0526): compare with `HEAD`, stage and unstage at once,
 * and the dialogs for discarding, committing and a file's history.
 */
import m from 'mithril';
import { toast } from 'mithril-materialized';

import type { FileManagerClient } from '../api/client/file-manager-client';
import type { FilePairRequest } from '../features/file-diff/file-diff-dialog';
import {
  GIT_COMMIT_ACTION_ID,
  GIT_COMPARE_HEAD_ACTION_ID,
  GIT_DISCARD_ACTION_ID,
  GIT_HISTORY_ACTION_ID,
  GIT_STAGE_ACTION_ID,
  GIT_UNSTAGE_ACTION_ID,
  type GitRequest,
} from '../features/git/git-actions';
import { errorText, t } from '../i18n';
import type { EntrySummary, GitFileDiffRequest, GitLogEntry, Location, PaneId } from '../models';

export interface GitFilesDeps {
  readonly client: () => FileManagerClient;
  readonly activePaneId: () => PaneId | undefined;
  readonly selectedEntries: (paneId: PaneId, ids?: readonly string[]) => readonly EntrySummary[];
  readonly paneFolder: (paneId: PaneId) => Location | undefined;
  readonly request: () => GitRequest | undefined;
  readonly setRequest: (request: GitRequest | undefined) => void;
  readonly compare: (pair: FilePairRequest) => void;
  /** Lists the pane's folder and its git state again. */
  readonly refresh: (paneId: PaneId, location: Location) => void;
  readonly commit: (
    paneId: PaneId,
    location: Location,
    message: string,
    amend: boolean,
  ) => Promise<void>;
}

export interface GitActionInvocation {
  readonly paneId?: PaneId;
  readonly selectedEntryIds?: readonly string[];
}

export interface GitFilesWiring {
  /** Carries out a git action; `false` for any other action. */
  run(actionId: string, invocation: GitActionInvocation | undefined): boolean;
  confirmDiscard(): Promise<void>;
  commit(message: string, amend: boolean): Promise<void>;
  showCommit(commit: GitLogEntry): Promise<void>;
  close(): void;
}

export function createGitFilesWiring(deps: GitFilesDeps): GitFilesWiring {
  const failed = (error: unknown): void => {
    toast({ html: t('gitFiles', 'failed', { error: errorText(error) }) });
  };

  async function compare(request: GitFileDiffRequest): Promise<void> {
    try {
      const sides = await deps.client().gitFileDiff(request);
      // A committed version is a throwaway copy; only the working file may be written.
      deps.compare({
        left: { ...sides.left, readOnly: true },
        right: request.commit == null ? sides.right : { ...sides.right, readOnly: true },
      });
    } catch (error) {
      failed(error);
    }
    m.redraw();
  }

  async function setStaged(
    paneId: PaneId,
    entries: readonly EntrySummary[],
    staged: boolean,
  ): Promise<void> {
    try {
      await deps.client().gitStage({ locations: entries.map((entry) => entry.location), staged });
      toast({ html: t('gitFiles', staged ? 'staged' : 'unstaged', entries.length) });
      const folder = deps.paneFolder(paneId);
      if (folder !== undefined) deps.refresh(paneId, folder);
    } catch (error) {
      failed(error);
    }
    m.redraw();
  }

  function open(request: GitRequest): void {
    deps.setRequest(request);
    m.redraw();
  }

  function close(): void {
    deps.setRequest(undefined);
    m.redraw();
  }

  return {
    run(actionId, invocation) {
      const paneId = invocation?.paneId ?? deps.activePaneId();
      if (paneId === undefined) return false;
      const entries = () => deps.selectedEntries(paneId, invocation?.selectedEntryIds);
      if (actionId === GIT_COMMIT_ACTION_ID) {
        const location = deps.paneFolder(paneId);
        if (location !== undefined) open({ type: 'commit', paneId, location });
        return true;
      }
      if (actionId === GIT_STAGE_ACTION_ID || actionId === GIT_UNSTAGE_ACTION_ID) {
        const selected = entries();
        if (selected.length > 0) {
          void setStaged(paneId, selected, actionId === GIT_STAGE_ACTION_ID);
        }
        return true;
      }
      const single =
        actionId === GIT_COMPARE_HEAD_ACTION_ID ||
        actionId === GIT_DISCARD_ACTION_ID ||
        actionId === GIT_HISTORY_ACTION_ID;
      if (!single) return false;
      const [entry] = entries();
      if (entry === undefined) return true;
      const { location, name } = entry;
      if (actionId === GIT_COMPARE_HEAD_ACTION_ID) void compare({ location });
      else if (actionId === GIT_DISCARD_ACTION_ID) {
        open({ type: 'discard', paneId, location, name });
      } else open({ type: 'history', paneId, location, name });
      return true;
    },

    async confirmDiscard() {
      const request = deps.request();
      if (request?.type !== 'discard') return;
      close();
      try {
        await deps.client().gitDiscard({ location: request.location });
        toast({ html: t('gitFiles', 'discarded', { name: request.name }) });
        deps.refresh(request.paneId, deps.paneFolder(request.paneId) ?? request.location);
      } catch (error) {
        failed(error);
      }
      m.redraw();
    },

    async commit(message, amend) {
      const request = deps.request();
      if (request?.type !== 'commit') return;
      close();
      await deps.commit(request.paneId, request.location, message, amend);
    },

    async showCommit(commit) {
      const request = deps.request();
      if (request?.type !== 'history') return;
      close();
      await compare({
        location: request.location,
        commit: {
          commitId: commit.commitId,
          path: commit.path,
          ...(commit.previousPath == null ? {} : { previousPath: commit.previousPath }),
        },
      });
    },

    close,
  };
}
