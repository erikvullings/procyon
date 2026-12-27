import {
  type AppState,
  applyAppPatches,
  type CapabilitiesState,
  capabilitiesPatch,
  createInitialAppState,
} from '../state';

/** The part of the shell's state the capability helpers read and write: the state tree. */
export interface CapabilitiesHost {
  appState: AppState | undefined;
}

const NONE: CapabilitiesState = createInitialAppState('mock').capabilities;

/** The probed capabilities; all unavailable before the state tree exists. */
export function capabilities(host: Pick<CapabilitiesHost, 'appState'>): CapabilitiesState {
  return host.appState?.capabilities ?? NONE;
}

/**
 * Records one probed capability through the state tree (ADR 0007), applied synchronously. A no-op
 * before the tree exists or when the value is unchanged.
 */
export function setCapability<K extends keyof CapabilitiesState>(
  host: CapabilitiesHost,
  key: K,
  value: CapabilitiesState[K],
): void {
  if (host.appState === undefined || host.appState.capabilities[key] === value) return;
  host.appState = applyAppPatches(host.appState, capabilitiesPatch({ [key]: value }));
}

/** The desktop app always has a shell; another host says whether its server offers one. */
export function terminalAvailable(host: Pick<CapabilitiesHost, 'appState'>): boolean {
  return host.appState?.ui.runtimeKind === 'tauri' || capabilities(host).embeddedTerminalSupported;
}
