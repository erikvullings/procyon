import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createFileDropZone, type FileDropZoneTarget } from './drop-zone';
import { beginPointerFileDrag } from './pointer-file-drag';

const root = () => document.body.firstElementChild as HTMLElement;

function mount(target: FileDropZoneTarget): void {
  const zone = createFileDropZone(() => target);
  m.mount(document.body.appendChild(document.createElement('div')), {
    view: () => m('nav', zone.container, [m('button', zone.item(0), 'a')]),
  });
}

function dragEvent(type: string): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'dataTransfer', { value: { types: [] } });
  return event;
}

describe('createFileDropZone', () => {
  afterEach(() => {
    m.mount(root(), null);
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it('accepts and highlights a browser drag only when the target does', () => {
    let valid = false;
    const onDrop = vi.fn();
    mount({ onDragOver: () => valid, onDrop });
    const button = document.querySelector('button') as HTMLButtonElement;

    const rejected = dragEvent('dragover');
    button.dispatchEvent(rejected);
    expect(rejected.defaultPrevented).toBe(false);

    valid = true;
    const accepted = dragEvent('dragover');
    button.dispatchEvent(accepted);
    expect(accepted.defaultPrevented).toBe(true);
    m.redraw.sync();
    expect(button.classList.contains('fm-drop-target')).toBe(true);

    button.dispatchEvent(dragEvent('drop'));
    expect(onDrop).toHaveBeenCalledWith(0, expect.anything());
    m.redraw.sync();
    expect(button.classList.contains('fm-drop-target')).toBe(false);
  });

  it('receives an in-app pointer drag', () => {
    const onDrop = vi.fn();
    mount({ onDragOver: () => true, onDrop });
    const button = document.querySelector('button') as HTMLButtonElement;
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => button,
    });
    beginPointerFileDrag(new PointerEvent('pointerdown', { button: 0, clientX: 0, clientY: 0 }), {
      index: 0,
      onStart: vi.fn(),
      onNativeDragOut: vi.fn(),
    });
    window.dispatchEvent(new PointerEvent('pointermove', { clientX: 20, clientY: 20 }));
    window.dispatchEvent(new PointerEvent('pointerup', { clientX: 20, clientY: 20 }));
    expect(onDrop).toHaveBeenCalledWith(0, expect.anything());
  });
});
