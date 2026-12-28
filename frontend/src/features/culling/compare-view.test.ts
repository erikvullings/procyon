import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CompareView } from './compare-view';
import { photoEntry } from './culling-test-support';

const root = document.createElement('div');
document.body.append(root);
afterEach(() => m.mount(root, null));

const entries = [photoEntry('a.jpg'), photoEntry('b.jpg'), photoEntry('c.jpg')];

function mount() {
  const onPromote = vi.fn();
  const onClose = vi.fn();
  m.mount(root, {
    view: () =>
      m(CompareView, {
        entries,
        loadImage: () => Promise.resolve('data:image/png;base64,AA=='),
        cullingFor: () => undefined,
        partnersOf: () => [],
        onPromote,
        onClose,
      }),
  });
  const press = (key: string) => {
    root
      .querySelector('.fm-compare')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
    m.redraw.sync();
  };
  return { onPromote, onClose, press };
}

describe('compare view', () => {
  it('promotes a photo only after confirmation', () => {
    const { onPromote, press } = mount();
    press('2');
    expect(onPromote).not.toHaveBeenCalled();
    press('Enter');
    expect(onPromote).toHaveBeenCalledWith(entries[1], [entries[0], entries[2]]);
  });

  it('takes the focus back when the confirmation closes', () => {
    const { press } = mount();
    press('1');
    const cancel = [...root.querySelectorAll<HTMLButtonElement>('.fm-compare-confirm button')].at(
      -1,
    );
    cancel?.focus();
    cancel?.click();
    m.redraw.sync();
    expect(document.activeElement).toBe(root.querySelector('.fm-compare'));
  });

  it('closes on Escape, cancelling a pending choice first', () => {
    const { onPromote, onClose, press } = mount();
    press('1');
    press('Escape');
    expect(onClose).not.toHaveBeenCalled();
    press('Escape');
    expect(onClose).toHaveBeenCalled();
    expect(onPromote).not.toHaveBeenCalled();
  });

  it('zooms and pans every picture together', async () => {
    const { press } = mount();
    await Promise.resolve();
    m.redraw.sync();
    press('+');
    press('ArrowLeft');
    const transforms = [...root.querySelectorAll('img')].map((image) => image.style.transform);
    expect(transforms).toHaveLength(3);
    expect(new Set(transforms).size).toBe(1);
    expect(transforms[0]).toContain('scale(1.25)');
  });
});

describe('compare view focus return (task 0530)', () => {
  it('gives focus back to the invoking element when it closes', () => {
    const invoker = document.createElement('button');
    document.body.append(invoker);
    invoker.focus();
    mount();
    expect(document.activeElement).toBe(root.querySelector('.fm-compare'));

    m.mount(root, null);

    expect(document.activeElement).toBe(invoker);
    invoker.remove();
  });
});
