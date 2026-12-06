import { type AppState, applyAppPatches, type OverlayId, overlayPatch } from '../state';

/** The part of the shell's state the overlay helpers read and write: the state tree. */
export interface OverlayHost {
  appState: AppState | undefined;
}

/** Whether the overlay is open; `false` before the state tree exists. */
export function isOverlayOpen(host: Pick<OverlayHost, 'appState'>, id: OverlayId): boolean {
  return host.appState?.overlays[id] ?? false;
}

/**
 * Opens or closes an overlay through the state tree (ADR 0007). Applied synchronously, like the
 * shell's other tree updates, so code that opens a dialog and reads it back in the same tick sees
 * it open. A no-op before the tree exists (the shell creates it before the first view).
 */
export function setOverlay(host: OverlayHost, id: OverlayId, open: boolean): void {
  if (host.appState === undefined || host.appState.overlays[id] === open) return;
  host.appState = applyAppPatches(host.appState, overlayPatch(id, open));
}
