import m from 'mithril';
import { describe, expect, it, vi } from 'vitest';
import { PdfLock } from './pdf-lock';

describe('PDF password prompt', () => {
  it('hands over the typed password and says when it was wrong', () => {
    const root = document.createElement('div');
    const onUnlock = vi.fn();
    m.mount(root, { view: () => m(PdfLock, { wrongPassword: true, onUnlock }) });
    expect(root.querySelector('[role="alert"]')).not.toBeNull();
    const form = root.querySelector('form') as HTMLFormElement;

    form.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(onUnlock).not.toHaveBeenCalled();
    const input = root.querySelector('input') as HTMLInputElement;
    input.value = 'secret';
    input.dispatchEvent(new Event('input'));
    form.dispatchEvent(new Event('submit', { cancelable: true }));

    expect(onUnlock).toHaveBeenCalledWith('secret');
    m.mount(root, null);
  });
});
