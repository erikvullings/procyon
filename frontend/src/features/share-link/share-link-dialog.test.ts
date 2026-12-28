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

const mountWith = (
  createShareLink: CreateShareLink,
  onCopy = vi.fn(),
  location = file,
): { onCopy: Mock } => {
  m.mount(root, {
    view: () =>
      m(ShareLinkDialog, {
        request: { location, name: 'report.txt' },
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

  it('asks an S3 file for an anyone-with-the-link download that lasts a day', async () => {
    const createShareLink: CreateShareLink = vi.fn().mockResolvedValue({ url: 'https://s3/x' });
    const location = { providerId: 's3', uri: 's3://c1/report.txt' };
    mountWith(createShareLink, vi.fn(), location);
    const before = Date.now();

    create();
    await settle();

    const sent = createShareLink.mock.calls[0]?.[0] as CreateShareLinkRequest;
    expect(sent).toMatchObject({ location, kind: 'view', scope: 'anonymous' });
    const lasts = Date.parse(sent.expiresAt ?? '') - before;
    expect(lasts).toBeGreaterThanOrEqual(24 * 3_600_000);
    expect(lasts).toBeLessThan(24 * 3_600_000 + 60_000);
    expect(root.querySelector('#share-link-expiry')).toBeNull();
    expect(root.textContent).not.toContain('Who can use it');
  });
});
