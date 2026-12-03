import { describe, expect, it } from 'vitest';
import { installWindowBlurMarker, isPaneFocused } from './window-focus';

function fakeWindow(hasFocus: () => boolean): { win: Window; doc: EventTarget } {
  const win = new EventTarget() as unknown as Window;
  const doc = Object.assign(new EventTarget(), { hasFocus, activeElement: null });
  Object.defineProperty(win, 'document', { value: doc });
  return { win, doc };
}

describe('installWindowBlurMarker', () => {
  it('marks the root while the window lacks focus and clears it on focus', () => {
    const root = document.createElement('html');
    let focused = false;
    const { win } = fakeWindow(() => focused);

    installWindowBlurMarker(win, root);
    expect(root.hasAttribute('data-window-blurred')).toBe(true);

    focused = true;
    win.dispatchEvent(new Event('focus'));
    expect(root.hasAttribute('data-window-blurred')).toBe(false);

    focused = false;
    win.dispatchEvent(new Event('blur'));
    expect(root.hasAttribute('data-window-blurred')).toBe(true);
  });

  it('tracks whether DOM focus is inside a file pane', () => {
    const root = document.createElement('html');
    const { win, doc } = fakeWindow(() => true);
    installWindowBlurMarker(win, root);
    expect(isPaneFocused()).toBe(false);

    const pane = document.createElement('div');
    pane.className = 'fm-pane';
    const row = document.createElement('button');
    pane.append(row);
    const popup = document.createElement('button');
    document.body.append(pane, popup);

    const focusin = new Event('focusin');
    Object.defineProperty(focusin, 'target', { value: row });
    doc.dispatchEvent(focusin);
    expect(isPaneFocused()).toBe(true);

    const focusout = new Event('focusout');
    Object.defineProperty(focusout, 'relatedTarget', { value: popup });
    doc.dispatchEvent(focusout);
    expect(isPaneFocused()).toBe(false);
    pane.remove();
    popup.remove();
  });
});
