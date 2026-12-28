import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { LanStatus, Location } from '../../models';
import { LanTransferDialog, type LanTransferDialogAttrs } from './lan-transfer-dialog';

let root: HTMLElement;

beforeEach(() => {
  vi.useFakeTimers();
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.useRealTimers();
});

const folder: Location = { providerId: 'local', uri: 'file:///Users/me/In%20box' };

const status: LanStatus = {
  enabled: true,
  deviceName: 'Mine',
  peers: [{ id: 'p1', name: 'Windows PC', online: true }],
  devices: [],
  offers: [{ id: 'o1', name: 'Windows PC', items: ['a.txt'], files: 1, bytes: 1 }],
};

const settle = async (): Promise<void> => {
  await vi.advanceTimersByTimeAsync(0);
  m.redraw.sync();
};

const press = (label: string): void => {
  [...root.querySelectorAll('button')].find((b) => b.textContent === label)?.click();
};

const mountDialog = (current: () => LanStatus = () => status) => {
  const updatePeer = vi.fn(async () => {});
  const attrs: LanTransferDialogAttrs = {
    request: { folder, sources: [] },
    status: async () => current(),
    configure: async () => {},
    openPairing: async () => '123456',
    closePairing: async () => {},
    pair: async () => {},
    updatePeer,
    removePeer: async () => {},
    send: async () => undefined,
    accept: async () => undefined,
    decline: async () => {},
    onCancel: () => {},
  };
  m.mount(root, { view: () => m(LanTransferDialog, attrs) });
  m.redraw.sync();
  return { updatePeer };
};

describe('LanTransferDialog', () => {
  it('says where accepted files go', async () => {
    mountDialog();
    await settle();

    expect(root.textContent).toContain('/Users/me/In box');
  });

  it('renames a paired computer', async () => {
    const { updatePeer } = mountDialog();
    await settle();
    const input = root.querySelector<HTMLInputElement>('input[aria-label="Windows PC"]');
    if (input === null) throw new Error('missing name input');
    input.value = 'Studio';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    m.redraw.sync();

    press('Rename');

    expect(updatePeer).toHaveBeenCalledWith('p1', 'Studio', undefined);
  });

  it('takes the pairing code away once it is used or has expired', async () => {
    let current = status;
    mountDialog(() => current);
    await settle();

    press('Show a pairing code');
    await settle();
    expect(root.textContent).toContain('123456');
    current = { ...status, peers: [...status.peers, { id: 'p2', name: 'Laptop', online: true }] };
    await vi.advanceTimersByTimeAsync(2500);
    m.redraw.sync();
    expect(root.textContent).not.toContain('123456');

    press('Show a pairing code');
    await settle();
    expect(root.textContent).toContain('123456');
    await vi.advanceTimersByTimeAsync(123_000);
    m.redraw.sync();
    expect(root.textContent).not.toContain('123456');
  });
});
