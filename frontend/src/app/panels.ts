import {
  type AppState,
  applyAppPatches,
  createInitialAppState,
  type EnvironmentState,
  environmentPatch,
  type PanelsState,
  panelPatch,
  type ShellUiState,
  uiPatch,
} from '../state';

/** The part of the shell's state these helpers read and write: the state tree. */
export interface TreeHost {
  appState: AppState | undefined;
}

const INITIAL = createInitialAppState('mock');

/** Live state of the long-running panels; their initial state before the tree exists. */
export function panels(host: Pick<TreeHost, 'appState'>): PanelsState {
  return host.appState?.panels ?? INITIAL.panels;
}

/** Replaces one panel's state through the state tree (ADR 0007), applied synchronously. */
export function setPanel<K extends keyof PanelsState>(
  host: TreeHost,
  key: K,
  value: PanelsState[K],
): void {
  if (host.appState === undefined || host.appState.panels[key] === value) return;
  host.appState = applyAppPatches(host.appState, panelPatch(key, value));
}

/** The lists the host and backend report; empty before the tree exists. */
export function environment(host: Pick<TreeHost, 'appState'>): EnvironmentState {
  return host.appState?.environment ?? INITIAL.environment;
}

/** Replaces one environment list or error through the state tree, applied synchronously. */
export function setEnvironment<K extends keyof EnvironmentState>(
  host: TreeHost,
  key: K,
  value: EnvironmentState[K],
): void {
  if (host.appState === undefined || host.appState.environment[key] === value) return;
  host.appState = applyAppPatches(host.appState, environmentPatch(key, value));
}

/** Shell chrome and settings-derived values; their initial state before the tree exists. */
export function ui(host: Pick<TreeHost, 'appState'>): ShellUiState {
  return host.appState?.ui ?? INITIAL.ui;
}

/** Replaces one shell chrome value through the state tree, applied synchronously. */
export function setUi<K extends keyof ShellUiState>(
  host: TreeHost,
  key: K,
  value: ShellUiState[K],
): void {
  if (host.appState === undefined || host.appState.ui[key] === value) return;
  host.appState = applyAppPatches(host.appState, uiPatch(key, value));
}
