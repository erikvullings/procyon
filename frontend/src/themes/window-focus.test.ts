import { describe, expect, it } from 'vitest';
import { installWindowBlurMarker } from './window-focus';

describe('installWindowBlurMarker', () => {
  it('marks the root while the window lacks focus and clears it on focus', () => {
    const root = document.createElement('html');
    const win = new EventTarget() as unknown as Window;
    let focused = false;
    Object.defineProperty(win, 'document', { value: { hasFocus: () => focused } });

    installWindowBlurMarker(win, root);
    expect(root.hasAttribute('data-window-blurred')).toBe(true);

    focused = true;
    win.dispatchEvent(new Event('focus'));
    expect(root.hasAttribute('data-window-blurred')).toBe(false);

    focused = false;
    win.dispatchEvent(new Event('blur'));
    expect(root.hasAttribute('data-window-blurred')).toBe(true);
  });
});
