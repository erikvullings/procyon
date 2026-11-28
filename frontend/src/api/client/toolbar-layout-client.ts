import type { ToolbarLayout } from '../../models/toolbar-layout';

/**
 * The window toolbar's saved layout. `undefined` means the user has never changed it, so the
 * shipped default applies; resetting returns to that state.
 */
export interface ToolbarLayoutClient {
  getToolbarLayout(signal?: AbortSignal): Promise<ToolbarLayout | undefined>;
  saveToolbarLayout(layout: ToolbarLayout, signal?: AbortSignal): Promise<ToolbarLayout>;
  resetToolbarLayout(signal?: AbortSignal): Promise<void>;
}
