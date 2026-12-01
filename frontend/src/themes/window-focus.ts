/**
 * Marks the document while the window is not focused. The cursor and marked-row fills are gated
 * on `:focus-within`, but WebKit (Tauri) can keep the last computed fill after the window blurs.
 * Toggling an attribute forces a restyle, so the fill and its inverted text are cleared together.
 */
export function installWindowBlurMarker(
  win: Window = window,
  root: HTMLElement = document.documentElement,
): void {
  const sync = (): void => {
    root.toggleAttribute('data-window-blurred', !win.document.hasFocus());
  };
  win.addEventListener('blur', sync);
  win.addEventListener('focus', sync);
  sync();
}
