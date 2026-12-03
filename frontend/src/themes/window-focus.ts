import m from 'mithril';

let blurred = false;
let paneFocusTracked = false;
let paneFocused = false;

/**
 * Whether DOM focus is inside a file pane. The cursor and marked-row fills need it (`:focus-within`
 * in `theme.css`), so a view that picks icon colours for those fills must too. Reads `true` until
 * `installWindowBlurMarker` starts tracking, so views rendered without it (tests) keep the fills.
 */
export function isPaneFocused(): boolean {
  return !paneFocusTracked || paneFocused;
}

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
  const syncPane = (target: EventTarget | null): void => {
    const next = target instanceof Element && target.closest('.fm-pane') !== null;
    if (next === paneFocused) return;
    paneFocused = next;
    m.redraw();
  };
  paneFocusTracked = true;
  paneFocused = win.document.activeElement?.closest('.fm-pane') != null;
  win.document.addEventListener('focusin', (event) => syncPane(event.target));
  win.document.addEventListener('focusout', (event) => syncPane(event.relatedTarget));
  win.addEventListener('blur', sync);
  win.addEventListener('focus', sync);
  sync();
}
