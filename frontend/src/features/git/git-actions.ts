/** Git actions on files (task 0526): their ids and the dialogs they open. */
import type { Location, PaneId } from '../../models';

export const GIT_COMPARE_HEAD_ACTION_ID = 'client.gitCompareHead';
export const GIT_DISCARD_ACTION_ID = 'client.gitDiscard';
export const GIT_STAGE_ACTION_ID = 'client.gitStage';
export const GIT_UNSTAGE_ACTION_ID = 'client.gitUnstage';
export const GIT_COMMIT_ACTION_ID = 'client.gitCommit';
export const GIT_HISTORY_ACTION_ID = 'client.gitHistory';

/** Actions on exactly one file of a working tree. */
export const GIT_SINGLE_FILE_ACTION_IDS: ReadonlySet<string> = new Set([
  GIT_COMPARE_HEAD_ACTION_ID,
  GIT_DISCARD_ACTION_ID,
  GIT_HISTORY_ACTION_ID,
]);

/** Actions on a selection of a working tree. */
export const GIT_SELECTION_ACTION_IDS: ReadonlySet<string> = new Set([
  GIT_STAGE_ACTION_ID,
  GIT_UNSTAGE_ACTION_ID,
]);

export const GIT_ACTION_IDS: readonly string[] = [
  GIT_COMPARE_HEAD_ACTION_ID,
  GIT_HISTORY_ACTION_ID,
  GIT_STAGE_ACTION_ID,
  GIT_UNSTAGE_ACTION_ID,
  GIT_COMMIT_ACTION_ID,
  GIT_DISCARD_ACTION_ID,
];

/** The open git dialog. `paneId` is the pane to list again afterwards. */
export type GitRequest =
  | { type: 'discard'; paneId: PaneId; location: Location; name: string }
  | { type: 'history'; paneId: PaneId; location: Location; name: string }
  | { type: 'commit'; paneId: PaneId; location: Location };
