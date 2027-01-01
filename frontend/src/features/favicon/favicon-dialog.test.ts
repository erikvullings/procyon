import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createFaviconController, type FaviconClient } from './favicon-controller';
import { FaviconDialog } from './favicon-dialog';

const request = {
  source: { providerId: 'local', uri: 'file:///work/logo.png' },
  name: 'logo.png',
  folder: { providerId: 'local', uri: 'file:///work' },
};

function mount(createFavicon: FaviconClient['createFavicon']) {
  const root = document.body.appendChild(document.createElement('div'));
  const controller = createFaviconController({ createFavicon }, request, m.redraw, () => {});
  m.mount(root, {
    view: () => m(FaviconDialog, { controller, onClose: () => {}, notify: () => {} }),
  });
  const button = (label: string) =>
    [...root.querySelectorAll<HTMLElement>('button, .modal-footer a')].find(
      (element) => element.textContent?.trim() === label,
    );
  return { root, controller, button };
}

describe('favicon dialog', () => {
  afterEach(() => {
    document.body.innerHTML = '';
  });

  it('offers to replace or keep both, then shows the HTML to copy', async () => {
    const createFavicon = vi
      .fn<FaviconClient['createFavicon']>()
      .mockRejectedValueOnce(Object.assign(new Error('x'), { code: 'destinationAlreadyExists' }))
      .mockResolvedValueOnce({
        folder: { providerId: 'local', uri: 'file:///work/favicon' },
        files: [],
        html: '<link rel="manifest">',
      });
    const { root, button } = mount(createFavicon);
    expect(root.textContent).toContain('logo.png');

    button('Create')?.click();
    await vi.waitFor(() => expect(button('Replace icons')).toBeDefined());
    expect(button('Keep both')).toBeDefined();

    button('Replace icons')?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('textarea')?.value).toBe('<link rel="manifest">'),
    );
    expect(createFavicon).toHaveBeenLastCalledWith(
      expect.objectContaining({ conflict: 'replace' }),
    );
    expect(button('Copy HTML')).toBeDefined();
  });
});
