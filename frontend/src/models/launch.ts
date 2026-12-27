import type { PaneId, TabId } from './ids';

/** An entry a launch asked to put the cursor on, in a tab it just opened. */
export interface LaunchReveal {
  readonly paneId: PaneId;
  readonly tabId: TabId;
  readonly name: string;
}
