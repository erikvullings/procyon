import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { PermanentDeleteDialog } from './permanent-delete-dialog';

let root: HTMLElement;
const formatSettings = { sizeFormat: 'binary', dateFormat: 'medium' } as const;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('PermanentDeleteDialog', () => {
  it('shows the selected sources without inventing totals before planning', () => {
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open: true,
          sources: [{ providerId: 'local', uri: 'file:///tmp/cache/uv' }],
          formatSettings,
          onConfirm: vi.fn(),
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();
    const dialog = root.querySelector('.fm-permanent-delete-modal');
    expect(dialog?.textContent).toContain('Counting will begin after you confirm');
    expect(dialog?.textContent).toContain('uv');
    expect(dialog?.textContent).not.toContain('0 items');
    expect(dialog?.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.disabled).toBe(
      false,
    );
  });
  it('states exact totals and defaults focus to permanent delete', () => {
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open: true,
          operationId: 'delete-1',
          itemCount: 12,
          totalBytes: 4096,
          formatSettings,
          onConfirm: vi.fn(),
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();

    expect(root.textContent).toContain('12 items (4 K)');
    expect(root.textContent).toContain('irreversible');
    expect(document.activeElement?.textContent).toBe('Delete permanently');
  });

  it('moves Tab from permanent delete to cancel', () => {
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open: true,
          operationId: 'delete-1',
          itemCount: 1,
          totalBytes: 10,
          formatSettings,
          onConfirm: vi.fn(),
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();

    const confirm = root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm');
    confirm?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }),
    );
    expect(document.activeElement).toBe(
      root.querySelector<HTMLButtonElement>('.fm-permanent-delete-cancel'),
    );
  });

  it('cycles Tab only between cancel and permanent delete', () => {
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open: true,
          operationId: 'delete-1',
          itemCount: 1,
          totalBytes: 10,
          formatSettings,
          onConfirm: vi.fn(),
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();

    const confirm = root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm');
    confirm?.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Tab',
        shiftKey: true,
        bubbles: true,
        cancelable: true,
      }),
    );
    expect(document.activeElement).toBe(
      root.querySelector<HTMLButtonElement>('.fm-permanent-delete-cancel'),
    );
  });

  it('closes immediately after permanent delete is confirmed', () => {
    const onConfirm = vi.fn();
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open: true,
          operationId: 'delete-1',
          itemCount: 1,
          totalBytes: 1024,
          formatSettings,
          onConfirm,
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();

    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
    m.redraw.sync();

    expect(onConfirm).toHaveBeenCalledOnce();
    expect(root.querySelector('[role="dialog"]')?.getAttribute('aria-hidden') ?? 'true').toBe(
      'true',
    );
  });

  it('closes immediately when confirming before planning finishes', () => {
    let open = true;
    let finish: (() => void) | undefined;
    const onConfirm = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open,
          sources: [{ providerId: 'local', uri: 'file:///tmp/cache/uv' }],
          formatSettings,
          onConfirm,
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();

    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
    m.redraw.sync();
    expect(onConfirm).toHaveBeenCalledOnce();
    expect(root.querySelector('[role="dialog"]')?.getAttribute('aria-hidden') ?? 'true').toBe(
      'true',
    );
    open = false;
    m.redraw.sync();
    open = true;
    m.redraw.sync();
    expect(root.querySelector('[role="dialog"]')?.getAttribute('aria-hidden')).toBe('false');
    finish?.();
  });

  it('reopens when the backend rejects the confirmation', async () => {
    const onConfirm = vi.fn(() => Promise.reject(new Error('failed')));
    m.mount(root, {
      view: () =>
        m(PermanentDeleteDialog, {
          open: true,
          operationId: 'delete-1',
          itemCount: 1,
          totalBytes: 1024,
          formatSettings,
          onConfirm,
          onCancel: vi.fn(),
        }),
    });
    m.redraw.sync();

    root.querySelector<HTMLButtonElement>('.fm-permanent-delete-confirm')?.click();
    await Promise.resolve();
    m.redraw.sync();

    expect(root.querySelector('[role="dialog"]')?.getAttribute('aria-hidden')).toBe('false');
  });
});
