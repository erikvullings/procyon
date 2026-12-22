import m from 'mithril';
import { describe, expect, it } from 'vitest';

import { ArchiveCreateDialog, archiveFileName } from './archive-create-dialog';

describe('archiveFileName', () => {
  it('adds the selected format extension and rejects unsafe names', () => {
    expect(archiveFileName('backup', 'zip')).toEqual({ value: 'backup.zip' });
    expect(archiveFileName('backup.7z', 'sevenZip')).toEqual({ value: 'backup.7z' });
    expect(archiveFileName('../escape', 'zip')).toEqual({ error: 'Use a single archive name.' });
  });
});

describe('ArchiveCreateDialog', () => {
  it('displays the selected format and ZIP compression level in visible native selects', () => {
    const root = document.createElement('div');
    document.body.appendChild(root);
    m.mount(root, {
      view: () =>
        m(ArchiveCreateDialog, {
          open: true,
          moveSources: false,
          onConfirm: () => undefined,
          onCancel: () => undefined,
        }),
    });

    try {
      const selects = [...root.querySelectorAll<HTMLSelectElement>('select')];
      expect(
        selects.map((select) => [select.className, select.selectedOptions[0]?.textContent]),
      ).toEqual([
        ['browser-default', 'ZIP'],
        ['browser-default', 'Normal'],
      ]);
      const format = selects[0];
      const compression = selects[1];
      if (format === undefined) throw new Error('Archive format select is missing');
      if (compression === undefined) throw new Error('ZIP compression select is missing');
      expect(format.value).toBe('zip');
      expect(compression.value).toBe('6');
      compression.value = '9';
      compression.dispatchEvent(new Event('change', { bubbles: true }));
      m.redraw.sync();
      expect(root.querySelectorAll<HTMLSelectElement>('select')[1]?.value).toBe('9');
      format.value = 'sevenZip';
      format.dispatchEvent(new Event('change', { bubbles: true }));
      m.redraw.sync();
      expect(
        [...root.querySelectorAll<HTMLSelectElement>('select')].map((select) => [
          select.className,
          select.selectedOptions[0]?.textContent,
        ]),
      ).toEqual([['browser-default', '7z']]);
      expect(root.querySelector<HTMLSelectElement>('select')?.value).toBe('sevenZip');
    } finally {
      m.mount(root, null);
      root.remove();
    }
  });
});

describe('archive options', () => {
  function mount(onConfirm: (...args: unknown[]) => void): HTMLElement {
    const root = document.createElement('div');
    document.body.appendChild(root);
    m.mount(root, {
      view: () =>
        m(ArchiveCreateDialog, {
          open: true,
          moveSources: false,
          suggestedName: 'pack',
          onConfirm,
          onCancel: () => undefined,
        }),
    });
    return root;
  }

  function choose(root: HTMLElement, format: string): void {
    const select = root.querySelector<HTMLSelectElement>('select');
    if (select === null) throw new Error('format select missing');
    select.value = format;
    select.dispatchEvent(new Event('change', { bubbles: true }));
    m.redraw.sync();
  }

  function type(root: HTMLElement, selector: string, value: string): void {
    const input = root.querySelector<HTMLInputElement>(selector);
    if (input === null) throw new Error(`${selector} missing`);
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    m.redraw.sync();
  }

  function confirmButton(): HTMLButtonElement {
    const buttons = [...document.querySelectorAll<HTMLButtonElement>('button')];
    const button = buttons.find((candidate) => candidate.textContent === 'Create');
    if (button === undefined) throw new Error('Create button missing');
    return button;
  }

  it('names every format with its own extension', () => {
    expect(archiveFileName('a', 'tarGz')).toEqual({ value: 'a.tar.gz' });
    expect(archiveFileName('a.TAR.ZST', 'tarZst')).toEqual({ value: 'a.TAR.ZST' });
    expect(archiveFileName('a', 'tar')).toEqual({ value: 'a.tar' });
    expect(archiveFileName('a', 'tarXz')).toEqual({ value: 'a.tar.xz' });
  });

  it('offers a password and volume size, and passes them on', () => {
    const calls: unknown[][] = [];
    const root = mount((...args) => calls.push(args));
    try {
      choose(root, 'sevenZip');
      expect(root.querySelector('#archive-create-password')).not.toBeNull();
      type(root, '#archive-create-password', 'hunter2');
      const names = [...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')];
      expect(names).toHaveLength(1);
      names[0]?.click();
      type(root, '#archive-create-split', '100');
      confirmButton().click();
      expect(calls).toEqual([
        [
          'pack.7z',
          'sevenZip',
          undefined,
          { password: 'hunter2', encryptNames: true, splitMegabytes: 100 },
        ],
      ]);
    } finally {
      m.mount(root, null);
      root.remove();
    }
  });

  it('hides the password for tar and drops it from the request', () => {
    const calls: unknown[][] = [];
    const root = mount((...args) => calls.push(args));
    try {
      type(root, '#archive-create-password', 'secret');
      choose(root, 'tarGz');
      expect(root.querySelector('#archive-create-password')).toBeNull();
      confirmButton().click();
      expect(calls).toEqual([['pack.tar.gz', 'tarGz', 6, undefined]]);
    } finally {
      m.mount(root, null);
      root.remove();
    }
  });

  it('blocks a volume size that is not a whole number of megabytes', () => {
    const calls: unknown[][] = [];
    const root = mount((...args) => calls.push(args));
    try {
      type(root, '#archive-create-split', '0');
      expect(root.textContent).toContain('Volumes must be at least 1 MB.');
      confirmButton().click();
      expect(calls).toEqual([]);
    } finally {
      m.mount(root, null);
      root.remove();
    }
  });
});
