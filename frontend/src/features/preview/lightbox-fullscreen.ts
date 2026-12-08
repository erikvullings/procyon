import type { WindowHostClient } from '../../api/client/window-host-client';

/** The window-host calls full screen needs; a browser host reports `hasNativeWindow: false`. */
export type LightboxWindowHost = Pick<
  WindowHostClient,
  'hasNativeWindow' | 'isWindowFullscreen' | 'setWindowFullscreen'
>;

let enteredNativeFullscreen = false;

/**
 * Toggles full screen for the lightbox: the desktop window when the host has one, the element
 * elsewhere. Failures (a host that forbids it) are swallowed: the lightbox already fills the window.
 */
export async function toggleLightboxFullscreen(
  element: HTMLElement,
  host: LightboxWindowHost | undefined,
): Promise<void> {
  try {
    if (host?.hasNativeWindow === true) {
      const on = await host.isWindowFullscreen();
      await host.setWindowFullscreen(!on);
      enteredNativeFullscreen = !on;
      return;
    }
    if (document.fullscreenElement === element) await document.exitFullscreen();
    else await element.requestFullscreen();
  } catch {
    // Not available in this host.
  }
}

/** Leaves any full screen the lightbox entered; called when the lightbox goes away. */
export async function leaveLightboxFullscreen(
  element: HTMLElement | undefined,
  host: LightboxWindowHost | undefined,
): Promise<void> {
  try {
    if (host?.hasNativeWindow === true) {
      if (!enteredNativeFullscreen) return;
      enteredNativeFullscreen = false;
      await host.setWindowFullscreen(false);
      return;
    }
    if (element !== undefined && document.fullscreenElement === element) {
      await document.exitFullscreen();
    }
  } catch {
    // Already left.
  }
}
