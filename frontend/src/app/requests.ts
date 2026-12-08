import { type AppState, applyAppPatches, type RequestsState, requestPatch } from '../state';

/** The part of the shell's state the request helpers read and write: the state tree. */
export interface RequestsHost {
  appState: AppState | undefined;
}

const NONE: RequestsState = {};

/** The open dialogs' request payloads; empty before the state tree exists. */
export function requests(host: Pick<RequestsHost, 'appState'>): RequestsState {
  return host.appState?.requests ?? NONE;
}

/**
 * Sets or clears one dialog request through the state tree (ADR 0007), applied synchronously so
 * code that opens a dialog and reads the request back in the same tick sees it. A no-op before the
 * tree exists.
 */
export function setRequest<K extends keyof RequestsState>(
  host: RequestsHost,
  key: K,
  value: RequestsState[K],
): void {
  if (host.appState === undefined || host.appState.requests[key] === value) return;
  host.appState = applyAppPatches(host.appState, requestPatch(key, value));
}
