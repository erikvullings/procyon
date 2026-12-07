import type { WorkspaceProjection } from '../models';
import { type AppState, applyAppPatches, createInitialAppState, uiPatch } from '../state';

/**
 * A state tree whose loaded workspace is the given (usually partial) projection, for tests that
 * build a bare shell object instead of mounting the whole shell.
 */
export function appStateWithWorkspace(
  workspace: unknown,
  base: AppState = createInitialAppState('mock'),
): AppState {
  return applyAppPatches(base, uiPatch('workspace', workspace as WorkspaceProjection));
}
