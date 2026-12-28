import m from 'mithril';
import { type ModalAttrs, ModalPanel } from 'mithril-materialized';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { LazyModalPanel } from '../components/lazy-modal-panel';
import { captureFocus } from '../utilities/focus-return';
import { createModalFocusFallback } from './modal-focus-fallback';

let root: HTMLElement;
let invoker: HTMLButtonElement;
let elsewhere: HTMLButtonElement;

const frames = async (): Promise<void> => {
  for (let index = 0; index < 3; index += 1) {
    await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
  }
};

beforeEach(() => {
  root = document.createElement('div');
  invoker = document.createElement('button');
  elsewhere = document.createElement('button');
  document.body.append(invoker, elsewhere, root);
});

afterEach(() => {
  m.mount(root, null);
  document.body.innerHTML = '';
});

function mountDialog(
  state: { open: boolean },
  panel: m.ComponentTypes<ModalAttrs> = LazyModalPanel,
): void {
  m.mount(root, {
    view: () => m(panel, { title: 'Dialog', isOpen: state.open, buttons: [{ label: 'OK' }] }),
  });
}

describe('focus return', () => {
  for (const [name, panel] of [
    ['LazyModalPanel', LazyModalPanel],
    ['ModalPanel', ModalPanel],
  ] as const) {
    it(`${name} gives focus back to the invoking element`, async () => {
      const state = { open: false };
      mountDialog(state, panel);
      invoker.focus();
      state.open = true;
      m.redraw.sync();
      root.querySelector<HTMLButtonElement>('.modal-footer button, .modal-footer a')?.focus();

      state.open = false;
      m.redraw.sync();
      await frames();

      expect(document.activeElement).toBe(invoker);
    });
  }

  it('falls back to the app when the invoking element is gone', async () => {
    const focusDefault = vi.fn(() => elsewhere.focus());
    const check = createModalFocusFallback(focusDefault);
    const state = { open: false };
    mountDialog(state);
    invoker.focus();
    state.open = true;
    m.redraw.sync();
    check();
    invoker.remove();

    state.open = false;
    m.redraw.sync();
    check();
    await frames();

    expect(focusDefault).toHaveBeenCalledOnce();
    expect(document.activeElement).toBe(elsewhere);
  });

  it('leaves a successful restore alone', async () => {
    const focusDefault = vi.fn();
    const check = createModalFocusFallback(focusDefault);
    const state = { open: false };
    mountDialog(state);
    invoker.focus();
    state.open = true;
    m.redraw.sync();
    check();
    state.open = false;
    m.redraw.sync();
    check();
    await frames();

    expect(focusDefault).not.toHaveBeenCalled();
  });

  it('captureFocus restores only a connected element', () => {
    invoker.focus();
    const restore = captureFocus();
    elsewhere.focus();
    restore();
    expect(document.activeElement).toBe(invoker);

    const gone = captureFocus();
    elsewhere.focus();
    invoker.remove();
    gone();
    expect(document.activeElement).toBe(elsewhere);
  });
});
