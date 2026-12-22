import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from 'vitest';

import type { CreateShareLinkRequest, ShareLink } from '../../models';

import { ShareLinkDialog } from './share-link-dialog';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const file = { providerId: 'onedrive', uri: 'onedrive://c1/report.txt' };

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

type CreateShareLink = Mock<(request: CreateShareLinkRequest) => Promise<ShareLink>>;

const mountWith = (createShareLink: CreateShareLink, onCopy = vi.fn()): { onCopy: Mock } => {
  m.mount(root, {
    view: () =>
      m(ShareLinkDialog, {
        request: { location: file, name: 'report.txt' },
        client: { createShareLink },
        onCopy,
        onClose: vi.fn(),
      }),
  });
  m.redraw.sync();
  return { onCopy };
};

const create = (): void => {
  [...root.querySelectorAll('button')].find((b) => b.textContent === 'Create and copy')?.click();
};

describe('ShareLinkDialog', () => {
  it('asks for a view link for the organisation by default and copies what comes back', async () => {
    const createShareLink: CreateShareLink = vi
      .fn()
      .mockResolvedValue({ url: 'https://share.example/x' });
    const { onCopy } = mountWith(createShareLink);

    create();
    await settle();

    expect(createShareLink).toHaveBeenCalledWith({
      location: file,
      kind: 'view',
      scope: 'organization',
    });
    expect(onCopy).toHaveBeenCalledWith('https://share.example/x');
    expect(root.textContent).toContain('https://share.example/x');
  });

  it('sends the expiry day and shows a refusal', async () => {
    const createShareLink: CreateShareLink = vi.fn().mockRejectedValue(new Error('accessDenied'));
    mountWith(createShareLink);
    const input = root.querySelector<HTMLInputElement>('#share-link-expiry');
    if (input === null) throw new Error('missing expiry input');
    input.value = '2027-01-02';
    input.dispatchEvent(new Event('input', { bubbles: true }));

    create();
    await settle();

    const sent = createShareLink.mock.calls[0]?.[0] as { expiresAt?: string };
    expect(typeof sent.expiresAt).toBe('string');
    expect(root.textContent).toContain('Could not create the link: accessDenied');
  });
});
