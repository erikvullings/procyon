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
    request: { sources },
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

  it('shows why sharing failed', async () => {
    mountDialog({ start: vi.fn().mockRejectedValue(new Error('no network')) });
    await settle();

    press('Share');
    await settle();

    expect(root.textContent).toContain('no network');
  });
});
