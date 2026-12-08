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

/**
 * Replaces fields of a controller context's `state()` snapshot, for tests that change one value
 * after the context was built.
 */
export function patchContextState<S extends object>(
  context: { state: () => S },
  patch: Partial<S>,
): void {
  const previous = context.state.bind(context);
  context.state = () => ({ ...previous(), ...patch });
}
