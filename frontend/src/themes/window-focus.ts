import m from 'mithril';

let blurred = false;

/** True while the window lacks focus. Read by views that must restyle when it changes. */
export function isWindowBlurred(): boolean {
  return blurred;
}

/**
 * Tracks window focus. The cursor and marked-row fills are gated on `:focus-within`, but WebKit
 * (Tauri) keeps the last computed fill after the window blurs, and toggling the root attribute
 * alone does not clear it. Each row therefore also gets a class while blurred, and the views
 * redraw so that class is applied to the affected elements.
 */
export function installWindowBlurMarker(
  win: Window = window,
  root: HTMLElement = document.documentElement,
): void {
  const sync = (): void => {
    const next = !win.document.hasFocus();
    root.toggleAttribute('data-window-blurred', next);
    if (next === blurred) return;
    blurred = next;
    m.redraw();
  };
  win.addEventListener('blur', sync);
  win.addEventListener('focus', sync);
  sync();
}
