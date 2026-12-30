import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { TrashItem } from '../../models';
import { TrashDialog } from './trash-dialog';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const items: TrashItem[] = [
  {
    id: 'file:///trash/a.txt',
    name: 'a.txt',
    originalLocation: { providerId: 'local', uri: 'file:///docs/a.txt' },
    deletedAt: '2026-02-03T04:05:06',
    isDirectory: false,
    size: 3,
  },
  { id: 'file:///trash/orphan', name: 'orphan', isDirectory: true },
];

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

const buttons = (label: string): HTMLButtonElement[] =>
  [...root.querySelectorAll('button')].filter((b) => b.textContent === label);

async function open() {
  const client = {
    getTrash: vi.fn().mockResolvedValue(items),
    restoreTrashItems: vi.fn().mockResolvedValue(undefined),
    purgeTrashItems: vi.fn().mockResolvedValue({ removed: 2 }),
  };
  let isOpen = false;
  m.mount(root, {
    view: () => m(TrashDialog, { open: isOpen, client, onClose: vi.fn() }),
  });
  isOpen = true;
  m.redraw.sync();
  await settle();
  await settle();
  return client;
}

describe('TrashDialog', () => {
  it('lists the trash and restores an item whose origin is known', async () => {
    const client = await open();

    expect(root.textContent).toContain('a.txt');
    expect(root.textContent).toContain('/docs');
    const restore = buttons('Restore');
    expect(restore.map((button) => button.disabled)).toEqual([false, true]);
    restore[0]?.click();
    await settle();

    expect(client.restoreTrashItems).toHaveBeenCalledWith(['file:///trash/a.txt']);
    expect(client.getTrash).toHaveBeenCalledTimes(2);
  });

  it('empties the trash only after a second, explicit confirmation', async () => {
    const client = await open();

    buttons('Empty Trash')[0]?.click();
    await settle();
    expect(client.purgeTrashItems).not.toHaveBeenCalled();
    buttons('Delete 2 items permanently')[0]?.click();
    await settle();

    expect(client.purgeTrashItems).toHaveBeenCalledWith(items.map((item) => item.id));
  });

  it('cannot be emptied by a double-click, and the confirmation can be cancelled', async () => {
    const client = await open();
    const empty = buttons('Empty Trash')[0];

    empty?.click();
    await settle();
    empty?.click();
    buttons('Delete 2 items permanently')[0]?.dispatchEvent(
      new MouseEvent('click', { bubbles: true, detail: 2 }),
    );
    await settle();
    expect(client.purgeTrashItems).not.toHaveBeenCalled();

    buttons('Cancel')[0]?.click();
    await settle();
    expect(buttons('Delete 2 items permanently')).toEqual([]);
    expect(buttons('Empty Trash')[0]?.disabled).toBe(false);
  });

  it('says why the trash could not be read', async () => {
    const client = {
      getTrash: vi.fn().mockRejectedValue(new Error('disk gone')),
      restoreTrashItems: vi.fn(),
      purgeTrashItems: vi.fn(),
    };
    m.mount(root, { view: () => m(TrashDialog, { open: true, client, onClose: vi.fn() }) });
    await settle();
    await settle();

    expect(root.textContent).toContain('disk gone');
  });
});
