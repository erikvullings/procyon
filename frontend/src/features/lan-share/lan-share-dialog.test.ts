import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { LanShare, Location } from '../../models';
import { LanShareDialog, type LanShareDialogAttrs } from './lan-share-dialog';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const sources: Location[] = [{ providerId: 'local', uri: 'file:///tmp/photo.jpg' }];

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

const press = (label: string): void => {
  [...root.querySelectorAll('button')].find((b) => b.textContent === label)?.click();
};

const mountDialog = (overrides: Partial<LanShareDialogAttrs> = {}): void => {
  let shares: LanShare[] = [];
  const attrs: LanShareDialogAttrs = {
    request: { kind: 'lan', sources },
    start: vi.fn(async () => {
      const share = {
        id: 's1',
        url: 'http://192.168.1.2:4000/s/abc/',
        qrSvg: '<svg/>',
        names: ['photo.jpg'],
        expiresAt: Date.now() + 900_000,
      };
      shares = [share];
      return share;
    }),
    list: vi.fn(async () => shares),
    stop: vi.fn(async () => {
      shares = [];
    }),
    onCopy: vi.fn(),
    onCancel: vi.fn(),
    ...overrides,
  };
  m.mount(root, { view: () => m(LanShareDialog, attrs) });
  m.redraw.sync();
};

describe('LanShareDialog', () => {
  it('shares only when asked, then shows the code and address until stopped', async () => {
    const start = vi.fn().mockRejectedValue(new Error('unused'));
    mountDialog({ start });
    await settle();
    expect(start).not.toHaveBeenCalled();
    expect(root.textContent).toContain('Anyone on this network');
    mountDialog();
    await settle();

    press('Share');
    await settle();

    expect(root.querySelector('img')?.getAttribute('src')).toBe(
      `data:image/svg+xml;utf8,${encodeURIComponent('<svg/>')}`,
    );
    expect(root.textContent).toContain('http://192.168.1.2:4000/s/abc/');

    press('Stop sharing');
    await settle();

    expect(root.querySelector('img')).toBeNull();
  });

  it('lets files be sent back to the folder, without replacing any', async () => {
    const folder: Location = { providerId: 'local', uri: 'file:///tmp/in' };
    const start = vi.fn().mockResolvedValue(undefined);
    mountDialog({ request: { kind: 'lan', sources: [], folder }, start });
    await settle();
    const share = [...root.querySelectorAll('button')].find((b) => b.textContent === 'Share');
    expect(share?.disabled).toBe(true);

    const box = root.querySelector<HTMLInputElement>('input[type="checkbox"]');
    if (box === null) throw new Error('missing switch');
    box.click();
    m.redraw.sync();
    expect(root.textContent).toContain('can also send files');
    press('Share');
    await settle();

    expect(start).toHaveBeenCalledWith(expect.anything(), 15, { folder, policy: 'keepBoth' });
    expect(root.textContent).not.toContain('Replace');
  });

  it('offers hours for a server link, which has no code', async () => {
    const link = { id: 'l', url: 'https://h/api/v1/shared/x/', names: ['a'], expiresAt: 0 };
    const onCopy = vi.fn();
    mountDialog({ request: { kind: 'server', sources }, list: async () => [link], onCopy });
    await settle();

    expect(root.textContent).toContain('1 hour');
    expect(root.querySelector('img')).toBeNull();
    press('Copy');
    expect(onCopy).toHaveBeenCalledWith(link.url);
  });

  it('shows why sharing failed', async () => {
    mountDialog({ start: vi.fn().mockRejectedValue(new Error('no network')) });
    await settle();

    press('Share');
    await settle();

    expect(root.textContent).toContain('no network');
  });
});
