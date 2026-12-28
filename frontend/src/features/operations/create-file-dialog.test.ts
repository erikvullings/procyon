import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { DroppedFile } from '../drag-drop/dropped-text';
import { CreateFileDialog } from './create-file-dialog';

describe('CreateFileDialog for dropped content', () => {
  let root: HTMLElement;

  afterEach(() => {
    m.mount(root, null);
    document.body.replaceChildren();
  });

  function open(draft: DroppedFile, onConfirm: (name: string) => void): HTMLInputElement {
    root = document.body.appendChild(document.createElement('div'));
    let isOpen = false;
    m.mount(root, {
      view: () => m(CreateFileDialog, { open: isOpen, draft, onConfirm, onCancel: vi.fn() }),
    });
    isOpen = true;
    m.redraw.sync();
    m.redraw.sync();
    return document.getElementById('create-file-name') as HTMLInputElement;
  }

  it('suggests an editable name', () => {
    const onConfirm = vi.fn();
    const input = open({ name: 'Hello.txt', content: 'Hello' }, onConfirm);
    expect(input.value).toBe('Hello.txt');
    input.value = 'Other.txt';
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    expect(onConfirm).toHaveBeenCalledWith('Other.txt');
  });

  it('shows the address a download comes from', () => {
    open({ name: 'a.png', sourceUrl: 'https://example.com/a.png' }, vi.fn());
    expect(document.body.textContent).toContain('https://example.com/a.png');
  });
});
