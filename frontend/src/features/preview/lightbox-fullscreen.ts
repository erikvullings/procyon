/** Whether this page runs inside the Tauri desktop shell (no element fullscreen guarantee there). */
function inTauri(): boolean {
  return '__TAURI_INTERNALS__' in globalThis;
}

let enteredTauriFullscreen = false;

/**
 * Toggles full screen for the lightbox: the desktop window in Tauri, the element elsewhere. Failures
 * (a host that forbids it) are swallowed: the lightbox already fills the window.
 */
export async function toggleLightboxFullscreen(element: HTMLElement): Promise<void> {
  try {
    if (inTauri()) {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      const window = getCurrentWindow();
      const on = await window.isFullscreen();
      await window.setFullscreen(!on);
      enteredTauriFullscreen = !on;
      return;
    }
    if (document.fullscreenElement === element) await document.exitFullscreen();
    else await element.requestFullscreen();
  } catch {
    // Not available in this host.
  }
}

/** Leaves any full screen the lightbox entered; called when the lightbox goes away. */
export async function leaveLightboxFullscreen(element: HTMLElement | undefined): Promise<void> {
  try {
    if (inTauri()) {
      if (!enteredTauriFullscreen) return;
      enteredTauriFullscreen = false;
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().setFullscreen(false);
      return;
    }
    if (element !== undefined && document.fullscreenElement === element) {
      await document.exitFullscreen();
    }
  } catch {
    // Already left.
  }
}
