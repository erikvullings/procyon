import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createGeneratedDirectory } from '../../api/client/mock-directory-generator';
import type { EntrySummary } from '../../models';
import {
  DirectoryTable,
  type DirectoryTableAttrs,
  entryArraySource,
  SAMPLE_FILE_AGE_COLUMN,
} from './directory-table';
import type { NativeIconLoader } from './native-icon-loader';
import type { ThumbnailLoader } from './thumbnail-loader';

let root: HTMLElement;

function entry(overrides: Partial<EntrySummary> = {}): EntrySummary {
  return {
    id: 'entry-1',
    location: { providerId: 'file', uri: 'mock:///report.txt' },
    name: 'report.txt',
    kind: 'file',
    size: 1_024,
    modifiedAt: '2026-07-30T12:00:00.000Z',
    hidden: false,
    readOnly: false,
    extension: 'txt',
    metadataRevision: 1,
    ...overrides,
  };
}

function mount(attrs: DirectoryTableAttrs): void {
  m.mount(root, { view: () => m(DirectoryTable, attrs) });
}

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('DirectoryTable states', () => {
  it('tints only the default folder glyph, not native icon images', () => {
    const folder = entry({ kind: 'directory', name: 'Project' });
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([folder, entry()]),
      viewportHeight: 120,
    });
    expect(root.querySelectorAll('svg.fm-entry-icon.fm-default-folder-icon')).toHaveLength(1);
    expect(root.querySelectorAll('svg.fm-entry-icon:not(.fm-default-folder-icon)')).toHaveLength(1);

    const nativeIconLoader = {
      iconDataUri: vi.fn().mockReturnValue('data:image/png;base64,iVBORw=='),
    } as unknown as NativeIconLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([folder]),
      viewportHeight: 120,
      nativeIconLoader,
    });
    expect(root.querySelector('img.fm-native-entry-icon')).not.toBeNull();
    expect(root.querySelector('.fm-default-folder-icon')).toBeNull();
  });

  it('marks an active source directory without removing it from cursor navigation', () => {
    const directory = entry({
      id: 'folder',
      kind: 'directory',
      name: 'Project',
      location: { providerId: 'local', uri: 'file:///projects/Project' },
    });
    const onActivate = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([directory]),
      cursorIndex: 0,
      viewportHeight: 120,
      activeSourceStates: new Map([['local:file:///projects/Project', 'delete']]),
      onActivate,
    });

    const row = root.querySelector<HTMLElement>('.fm-directory-row[data-active-source="delete"]');
    expect(row?.textContent).toContain('Deleting');
    row?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    expect(onActivate).toHaveBeenCalledWith(0);
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([directory]),
      viewportHeight: 120,
      activeSourceStates: new Map([['local:file:///projects/Project', 'paused']]),
    });
    expect(root.querySelector('.fm-directory-row')?.textContent).toContain('Operation paused');
  });

  it('pins its hidden cursor announcement inside the scroll viewport', () => {
    mount({ state: { type: 'loaded' }, source: entryArraySource([entry()]), viewportHeight: 120 });

    const status = root.querySelector<HTMLElement>('.fm-visually-hidden');
    expect(status).not.toBeNull();
    if (status === null) return;
    const style = getComputedStyle(status);
    expect(style.top).toBe('0px');
    expect(style.left).toBe('0px');
  });

  it('overlays a loaded native icon and otherwise keeps the themed icon', () => {
    const nativeIconLoader = {
      iconDataUri: vi.fn().mockReturnValue('data:image/png;base64,iVBORw=='),
    } as unknown as NativeIconLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      viewportHeight: 120,
      nativeIconLoader,
    });

    const icon = root.querySelector<HTMLImageElement>('img.fm-native-entry-icon');
    expect(icon?.src).toBe('data:image/png;base64,iVBORw==');
    expect(icon?.width).toBe(16);
    expect(icon?.height).toBe(16);
    expect(root.querySelector('.fm-entry-icon:not(.fm-native-entry-icon)')).toBeNull();
  });

  it('overlays a loaded thumbnail and otherwise keeps the themed icon', () => {
    const thumbnailLoader = {
      thumbnailDataUri: vi.fn().mockReturnValue('data:image/jpeg;base64,/9j/4A=='),
    } as unknown as ThumbnailLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry({ extension: 'png' })]),
      viewportHeight: 120,
      thumbnailLoader,
    });

    const icon = root.querySelector<HTMLImageElement>('img.fm-thumbnail-entry-icon');
    expect(icon?.src).toBe('data:image/jpeg;base64,/9j/4A==');
    expect(icon?.width).toBe(16);
    expect(icon?.height).toBe(16);
    expect(thumbnailLoader.thumbnailDataUri).toHaveBeenCalledWith(
      expect.objectContaining({ extension: 'png' }),
      'small',
    );
  });

  it('prefers a loaded thumbnail over a loaded native icon for the same entry', () => {
    const nativeIconLoader = {
      iconDataUri: vi.fn().mockReturnValue('data:image/png;base64,iVBORw=='),
    } as unknown as NativeIconLoader;
    const thumbnailLoader = {
      thumbnailDataUri: vi.fn().mockReturnValue('data:image/jpeg;base64,/9j/4A=='),
    } as unknown as ThumbnailLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry({ extension: 'png' })]),
      viewportHeight: 120,
      nativeIconLoader,
      thumbnailLoader,
    });

    expect(root.querySelector('img.fm-thumbnail-entry-icon')).not.toBeNull();
    expect(root.querySelector('img.fm-native-entry-icon')).toBeNull();
  });

  it('skips fetching a thumbnail in list view for pdf, video, and comic entries', () => {
    const thumbnailLoader = {
      thumbnailDataUri: vi.fn().mockReturnValue('data:image/jpeg;base64,/9j/4A=='),
    } as unknown as ThumbnailLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'doc', name: 'doc.pdf', extension: 'pdf' }),
        entry({ id: 'clip', name: 'clip.mp4', extension: 'mp4' }),
        entry({ id: 'issue', name: 'issue.cbz', extension: 'cbz' }),
      ]),
      viewportHeight: 120,
      thumbnailLoader,
    });

    // A partial-page/first-frame preview reads fine at grid-tile size but not at this 16px
    // list-row size, so fetching one here would be wasted work the user can't make out anyway.
    expect(thumbnailLoader.thumbnailDataUri).not.toHaveBeenCalled();
    expect(root.querySelector('img.fm-thumbnail-entry-icon')).toBeNull();
  });

  it('falls back to the native icon while no thumbnail is available for the entry', () => {
    const nativeIconLoader = {
      iconDataUri: vi.fn().mockReturnValue('data:image/png;base64,iVBORw=='),
    } as unknown as NativeIconLoader;
    const thumbnailLoader = {
      thumbnailDataUri: vi.fn().mockReturnValue(undefined),
    } as unknown as ThumbnailLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry({ extension: 'txt' })]),
      viewportHeight: 120,
      nativeIconLoader,
      thumbnailLoader,
    });

    expect(root.querySelector('img.fm-native-entry-icon')).not.toBeNull();
    expect(root.querySelector('img.fm-thumbnail-entry-icon')).toBeNull();
  });

  it('renders bounded loading placeholders with an accessible status', () => {
    mount({ state: { type: 'loading' }, viewportHeight: 120 });

    expect(root.querySelector('[role="status"]')?.textContent).toContain('Loading directory');
    expect(root.querySelectorAll('.fm-directory-placeholder')).toHaveLength(6);
  });

  it('keeps existing rows visible while the next directory loads', () => {
    mount({
      state: { type: 'loading' },
      source: entryArraySource([entry()]),
      viewportHeight: 120,
    });

    expect(root.querySelector('.fm-entry-name')?.textContent).toBe('report');
    expect(root.querySelector('.fm-directory-row .fm-directory-type')?.textContent).toBe('txt');
    expect(root.querySelectorAll('.fm-directory-placeholder')).toHaveLength(0);
    expect(root.querySelector('[role="grid"]')?.getAttribute('aria-busy')).toBe('true');
  });

  it('renders an empty directory message', () => {
    mount({ state: { type: 'loaded' }, source: entryArraySource([]), viewportHeight: 120 });

    expect(root.querySelector('[role="status"]')?.textContent).toBe('This directory is empty.');
  });

  it('renders an error without requiring a source', () => {
    const onRetry = vi.fn();
    mount({
      state: { type: 'error', message: 'Permission denied' },
      viewportHeight: 120,
      onRetry,
    });

    const alert = root.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain('Permission denied');
    root.querySelector<HTMLButtonElement>('.fm-directory-retry')?.click();
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it('does not repeat the generic directory error as its detail', () => {
    mount({
      state: { type: 'error', message: 'Unable to load directory' },
      viewportHeight: 120,
    });

    expect(root.querySelector('[role="alert"]')?.textContent).toBe('Unable to load directory.');
  });

  it('names the directory that could not be loaded', () => {
    mount({
      state: { type: 'error', message: 'permission denied' },
      directoryName: 'Downloads',
      viewportHeight: 120,
    });

    const alert = root.querySelector('[role="alert"]');
    expect(alert?.querySelector('strong')?.textContent).toBe(
      'Unable to load directory “Downloads”.',
    );
    expect(alert?.textContent).toContain('permission denied');
  });
});

describe('DirectoryTable rows', () => {
  it('exposes selected rows as drag sources and resolves row drop events', () => {
    const onDragStart = vi.fn();
    const onDragOver = vi.fn(() => true);
    const onDrop = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry({ kind: 'directory' })]),
      selectedEntryIds: new Set(['entry-1']),
      onDragStart,
      onDragOver,
      onDrop,
    });

    const row = root.querySelector<HTMLElement>('.fm-directory-row');
    row?.dispatchEvent(new Event('dragstart', { bubbles: true }));
    const over = new Event('dragover', { bubbles: true, cancelable: true });
    row?.dispatchEvent(over);
    row?.dispatchEvent(new Event('drop', { bubbles: true }));

    expect(row?.draggable).toBe(true);
    expect(onDragStart).toHaveBeenCalledWith(0, expect.any(Event));
    expect(over.defaultPrevented).toBe(true);
    expect(onDrop).toHaveBeenCalledWith(0, expect.any(Event));
  });

  it('does not move the cursor when native drag-out returns a delayed click', () => {
    const onCursorChange = vi.fn();
    const onPointerDragOut = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      onCursorChange,
      onPointerDragStart: vi.fn(),
      onPointerDragOut,
    });

    const row = root.querySelector<HTMLElement>('.fm-directory-row');
    row?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 1,
      }),
    );
    window.dispatchEvent(
      new PointerEvent('pointermove', { clientX: -1, clientY: 10, pointerId: 1 }),
    );
    row?.click();

    expect(onPointerDragOut).toHaveBeenCalledExactlyOnceWith(0);
    expect(onCursorChange).not.toHaveBeenCalled();

    row?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        clientX: 10,
        clientY: 10,
        pointerId: 2,
      }),
    );
    window.dispatchEvent(new PointerEvent('pointerup', { pointerId: 2 }));
    row?.click();
    expect(onCursorChange).toHaveBeenCalledExactlyOnceWith(0, {
      ctrlKey: false,
      metaKey: false,
      shiftKey: false,
    });
  });

  it('keeps rendering when a listing carries the same entry id twice', () => {
    const errors = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const named = (id: string): EntrySummary =>
      entry({ id, name: id, location: { providerId: 'file', uri: `mock:///${id}` } });
    let entries = ['a'].map(named);
    m.mount(root, {
      view: () =>
        m(DirectoryTable, {
          state: { type: 'loaded' },
          source: entryArraySource(entries),
          viewportHeight: 200,
        }),
    });
    m.redraw.sync();
    for (const ids of [
      ['f', 'a', 'f', 'b', 'b', 'f', 'a'],
      ['b', 'a', 'a', 'f'],
      ['x', 'y'],
    ]) {
      entries = ids.map(named);
      m.redraw.sync();
    }

    expect(errors).not.toHaveBeenCalled();
    expect(
      [...root.querySelectorAll('.fm-directory-row')].map((row) => row.textContent?.slice(0, 1)),
    ).toEqual(['x', 'y']);
    errors.mockRestore();
  });

  it('does not stripe the empty space after a short listing', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      viewportHeight: 113,
    });

    expect(root.querySelectorAll('.fm-directory-row')).toHaveLength(1);
    expect(root.querySelectorAll('.fm-directory-row-filler')).toHaveLength(0);
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([]),
      viewportHeight: 113,
    });
    expect(root.querySelectorAll('.fm-directory-row-filler')).toHaveLength(0);
  });

  it('renders the themed icon matching each entry kind and extension', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'dir', name: 'Photos', kind: 'directory' }),
        entry({ id: 'link', name: 'shortcut', kind: 'symlink' }),
        entry({ id: 'image', name: 'photo.png', extension: 'png' }),
        entry({ id: 'plain', name: 'notes.txt', extension: 'txt' }),
      ]),
    });

    const rows = root.querySelectorAll('.fm-directory-row');
    expect(rows[0]?.querySelector('svg')?.getAttribute('class')).toContain('fm-icon-folder');
    expect(rows[1]?.querySelector('svg')?.getAttribute('class')).toContain('fm-icon-symlink');
    expect(rows[2]?.querySelector('svg')?.getAttribute('class')).toContain('fm-icon-image');
    expect(rows[3]?.querySelector('svg')?.getAttribute('class')).toContain('fm-icon-file');
  });

  it('renders a declarative file-age column alongside core columns', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ modifiedAt: new Date(Date.now() - 3_600_000).toISOString() }),
      ]),
      pluginColumns: [SAMPLE_FILE_AGE_COLUMN],
    });

    expect(root.querySelector('[role="grid"]')?.getAttribute('aria-colcount')).toBe('5');
    expect(root.querySelector('[data-column-id="sample.fileAge"]')?.textContent).toContain('Age');
    expect(root.querySelectorAll('.fm-directory-file-age').item(1)?.textContent).toBe('1h');
    expect(
      root
        .querySelector<HTMLElement>('.fm-directory-header')
        ?.style.getPropertyValue('--fm-compact-directory-grid-template'),
    ).toContain('minmax(4rem, 0.2fr)');
  });

  it('renders compact dates and full-value metadata titles without hiding columns', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry({ extension: 'webmanifest', size: 1_024 })]),
      formatSettings: {
        sizeFormat: 'binary',
        dateFormat: 'medium',
        locale: 'en-US',
        timeZone: 'UTC',
      },
    });

    expect(root.querySelector('.fm-directory-type span')?.getAttribute('title')).toBe(
      'webmanifest',
    );
    expect(root.querySelector('.fm-directory-size span')?.getAttribute('title')).toBe('1 K');
    const modified = root.querySelector('.fm-directory-modified > span');
    expect(modified?.getAttribute('title')).toBe('Jul 30, 2026, 12:00 PM');
    expect(modified?.querySelector('.fm-directory-modified-full')?.textContent).toBe(
      'Jul 30, 2026, 12:00 PM',
    );
    expect(modified?.querySelector('.fm-directory-modified-compact')?.textContent).toBe(
      '7/30/26, 12:00 PM',
    );
  });

  it('renders a single-letter git status badge before the Modified column, blank outside a working tree', () => {
    mount({
      state: { type: 'loaded' },
      showGitStatusColumn: true,
      source: entryArraySource([
        entry({ id: 'entry-1', name: 'modified.txt', gitStatus: 'modified' }),
        entry({ id: 'entry-2', name: 'staged.txt', gitStatus: 'staged' }),
        entry({ id: 'entry-3', name: 'untracked.txt', gitStatus: 'untracked' }),
        entry({ id: 'entry-4', name: 'ignored.txt', gitStatus: 'ignored' }),
        entry({ id: 'entry-5', name: 'clean.txt', gitStatus: 'clean' }),
        entry({ id: 'entry-6', name: 'outside.txt' }),
      ]),
    });

    const headers = Array.from(root.querySelectorAll('[role="columnheader"]'));
    const gitHeaderIndex = headers.findIndex(
      (header) => header.getAttribute('data-column-id') === 'core.gitStatus',
    );
    const modifiedHeaderIndex = headers.findIndex(
      (header) => header.getAttribute('data-column-id') === 'core.modified',
    );
    expect(gitHeaderIndex).toBeGreaterThanOrEqual(0);
    expect(gitHeaderIndex).toBeLessThan(modifiedHeaderIndex);
    expect(
      root
        .querySelector<HTMLElement>('.fm-directory-header')
        ?.style.getPropertyValue('--fm-compact-directory-grid-template'),
    ).toContain('minmax(1.75rem, 0.1fr)');

    const badges = root.querySelectorAll('.fm-directory-git-status-badge');
    expect(Array.from(badges).map((badge) => badge.textContent)).toEqual(['M', 'S', 'U', 'I']);
    const cells = root.querySelectorAll('[role="gridcell"].fm-directory-git-status');
    expect(cells.item(4)?.textContent).toBe('');
    expect(cells.item(5)?.textContent).toBe('');
  });

  it('marks online-only cloud placeholders with an accessible badge and leaves local files unmarked', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'entry-1', name: 'cloud.pdf', availability: 'onlineOnly' }),
        entry({ id: 'entry-2', name: 'local.pdf', availability: 'local' }),
        entry({ id: 'entry-3', name: 'unknown.pdf' }),
      ]),
    });

    const badges = root.querySelectorAll('.fm-directory-availability');
    expect(badges.length).toBe(1);
    expect(badges.item(0)?.getAttribute('aria-label')).toBe('Online only');
    expect(badges.item(0)?.closest('[role="row"]')?.textContent).toContain('cloud.pdf');
  });

  it('labels the iCloud states: downloading and a local copy that can be freed (task 0164)', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'entry-1', name: 'busy.pdf', availability: 'downloading' }),
        entry({ id: 'entry-2', name: 'icloud.pdf', availability: 'localEvictable' }),
      ]),
    });

    const labels = [...root.querySelectorAll('.fm-directory-availability')].map((badge) =>
      badge.getAttribute('aria-label'),
    );
    expect(labels).toEqual(['Downloading', 'On this device and in the cloud']);
  });

  it('activates sortable headers by click and keyboard and indicates the active direction', () => {
    const onSortChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      sort: [{ columnId: 'core.name', direction: 'ascending' }],
      onSortChange,
    });

    const nameHeader = root.querySelector<HTMLButtonElement>('[data-column-id="core.name"]');
    const sizeHeader = root.querySelector<HTMLButtonElement>('[data-column-id="core.size"]');

    expect(nameHeader?.getAttribute('aria-sort')).toBe('ascending');
    const indicator = nameHeader?.querySelector<SVGElement>('svg.fm-sort-indicator');
    expect(indicator?.getAttribute('viewBox')).toBe('0 0 16 16');
    expect(indicator?.getAttribute('width')).toBe('12');
    expect(indicator?.getAttribute('height')).toBe('12');
    expect(indicator?.querySelector('path')?.getAttribute('d')).toBe('M4 9 8 5l4 4');
    nameHeader?.click();
    sizeHeader?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    expect(onSortChange.mock.calls.map(([sort]) => sort)).toEqual([
      [{ columnId: 'core.name', direction: 'descending' }],
      [{ columnId: 'core.size', direction: 'ascending' }],
    ]);
  });

  it('sorts Modified newest-first on initial activation and describes the next action', () => {
    const onSortChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      onSortChange,
    });

    let modifiedHeader = root.querySelector<HTMLButtonElement>('[data-column-id="core.modified"]');
    expect(modifiedHeader?.title).toBe('Sort newest first');
    modifiedHeader?.click();
    expect(onSortChange).toHaveBeenLastCalledWith([
      { columnId: 'core.modified', direction: 'descending' },
    ]);

    m.mount(root, null);
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      sort: [{ columnId: 'core.modified', direction: 'descending' }],
      onSortChange,
    });
    modifiedHeader = root.querySelector<HTMLButtonElement>('[data-column-id="core.modified"]');
    expect(modifiedHeader?.title).toBe('Sort oldest first');
    modifiedHeader?.click();
    expect(onSortChange).toHaveBeenLastCalledWith([
      { columnId: 'core.modified', direction: 'ascending' },
    ]);
  });

  it('shows live width feedback while dragging a column resize handle, and persists the final width on release', () => {
    const onColumnWidthChange = vi.fn();
    // Mirrors `pane-content-builder.ts`, which rebuilds `columnWidths` as a brand-new array (and
    // brand-new entry objects) on every render, never a stable reference. A reconciliation check
    // that compared this attrs value by reference (rather than by value) mistook every mid-drag
    // redraw for a fresh authoritative update and stomped the live drag override back to the
    // stale persisted width, so a drag produced no visible feedback even though the final
    // dispatched width was still correct.
    const columnWidths = () => [
      { columnId: 'core.name', width: 200 },
      { columnId: 'core.extension', width: 80 },
    ];
    m.mount(root, {
      view: () =>
        m(DirectoryTable, {
          state: { type: 'loaded' },
          source: entryArraySource([entry()]),
          viewportHeight: 120,
          columnWidths: columnWidths(),
          onColumnWidthChange,
        }),
    });

    const handle = root.querySelector<HTMLElement>(
      '[data-column-id="core.name"] .fm-directory-resize-handle',
    );
    const button = handle?.closest('button');
    vi.spyOn(button as HTMLElement, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      top: 0,
      right: 200,
      bottom: 20,
      left: 0,
      width: 200,
      height: 20,
      toJSON: () => ({}),
    });

    handle?.dispatchEvent(new MouseEvent('pointerdown', { clientX: 200, bubbles: true }));
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: 250 }));
    // A redraw from anything else in the app mid-drag rebuilds `columnWidths` fresh (same values,
    // new array/object references) - simulated here directly, matching the real render path.
    m.redraw.sync();

    const header = root.querySelector<HTMLElement>('.fm-directory-header');
    expect(header?.style.gridTemplateColumns).toContain('250px');

    window.dispatchEvent(new MouseEvent('pointerup', { clientX: 250 }));
    expect(onColumnWidthChange).toHaveBeenCalledExactlyOnceWith('core.name', 250);
  });

  it('allows the extension column to resize below the shared 60px minimum', () => {
    const onColumnWidthChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      viewportHeight: 120,
      columnWidths: [{ columnId: 'core.extension', width: 80 }],
      onColumnWidthChange,
    });
    const handle = root.querySelector<HTMLElement>(
      '[data-column-id="core.extension"] .fm-directory-resize-handle',
    );
    vi.spyOn(handle?.closest('button') as HTMLElement, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      top: 0,
      right: 80,
      bottom: 20,
      left: 0,
      width: 80,
      height: 20,
      toJSON: () => ({}),
    });

    handle?.dispatchEvent(new MouseEvent('pointerdown', { clientX: 80, bubbles: true }));
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: 0 }));
    window.dispatchEvent(new MouseEvent('pointerup', { clientX: 0 }));

    expect(onColumnWidthChange).toHaveBeenCalledExactlyOnceWith('core.extension', 48);
  });

  it('highlights only the first in-word occurrence in every matching name', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'banana', name: 'banana-an.txt' }),
        entry({ id: 'cabana', name: 'cabana.txt' }),
      ]),
      nameMatchPrefix: 'an',
    });

    const matches = [...root.querySelectorAll('.fm-typeahead-match')];
    expect(matches.map((match) => match.textContent)).toEqual(['an', 'an']);
    expect(
      root.querySelectorAll('.fm-directory-row')[0]?.querySelector('.fm-entry-name')?.textContent,
    ).toBe('banana-an');
  });

  it('splits a search result row evenly between its shortened path and filename stem', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({
          location: { providerId: 'local', uri: 'file:///Users/erik/Documents/report.txt' },
        }),
      ]),
      showFullPath: true,
    });

    expect(root.querySelector('.fm-search-result-name')?.textContent).toBe('report');
    expect(root.querySelector('.fm-search-result-parent')?.textContent).toBe('~/Documents');
    expect(root.querySelector('.fm-search-result-parent')?.getAttribute('title')).toBe(
      '/Users/erik/Documents',
    );
    expect(root.querySelectorAll('.fm-search-result-path-part')).toHaveLength(1);
    expect(root.querySelector<HTMLElement>('.fm-directory-row')?.style.height).toBe('20px');
  });

  it('shows the source folder for each identically named hub result', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({
          id: 'one',
          name: 'SKILL.md',
          extension: 'md',
          location: { providerId: 'local', uri: 'file:///home/erik/.agents/skills/tasks/SKILL.md' },
        }),
        entry({
          id: 'two',
          name: 'SKILL.md',
          extension: 'md',
          location: {
            providerId: 'local',
            uri: 'file:///home/erik/.agents/skills/code-review/SKILL.md',
          },
        }),
      ]),
      groupByParent: true,
      groupByExtension: true,
      collapsibleGroups: true,
      showFullPath: true,
      homeDirectory: '/home/erik',
    });

    const paths = [...root.querySelectorAll('.fm-search-result-parent')];
    expect(paths.map((path) => path.textContent)).toEqual(['tasks', 'code-review']);
    expect(paths.map((path) => path.closest('.fm-tooltip')?.getAttribute('data-tooltip'))).toEqual([
      '~/.agents/skills/tasks/SKILL.md',
      '~/.agents/skills/code-review/SKILL.md',
    ]);
  });

  it('renders non-interactive home-relative parent group rows without changing entry indices', () => {
    const onCursorChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({
          id: 'downloads',
          name: 'a.txt',
          location: { providerId: 'local', uri: 'file:///Users/erik/Downloads/a.txt' },
        }),
        entry({
          id: 'documents',
          name: 'b.txt',
          location: { providerId: 'local', uri: 'file:///Users/erik/Documents/b.txt' },
        }),
      ]),
      groupByParent: true,
      cursorIndex: 1,
      onCursorChange,
    });

    expect(
      [...root.querySelectorAll('.fm-directory-group-row')].map((row) => row.textContent),
    ).toEqual(['~/Downloads', '~/Documents']);
    expect(root.querySelectorAll('.fm-directory-row')).toHaveLength(4);
    root
      .querySelectorAll<HTMLElement>('.fm-directory-row:not(.fm-directory-group-row)')[1]
      ?.click();
    expect(onCursorChange).toHaveBeenCalledWith(1, {
      shiftKey: false,
      ctrlKey: false,
      metaKey: false,
    });
    expect(root.querySelector('.fm-cursor-row .fm-entry-name')?.textContent).toBe('b');
  });

  it('collapses search folder rows without disturbing columns, widths, selection, or row density', () => {
    const onCursorChange = vi.fn();
    const entries = [
      entry({
        id: 'first',
        name: 'page_000.png',
        extension: 'png',
        location: { providerId: 'local', uri: 'file:///library/A/page_000.png' },
      }),
      entry({
        id: 'second',
        name: 'page_001.png',
        extension: 'png',
        location: { providerId: 'local', uri: 'file:///library/A/page_001.png' },
      }),
      entry({
        id: 'third',
        name: 'report.pdf',
        extension: 'pdf',
        location: { providerId: 'local', uri: 'file:///library/B/report.pdf' },
      }),
    ];
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(entries),
      groupByParent: true,
      collapsibleGroups: true,
      groupScope: 'search://local/synthetic-png',
      showFullPath: true,
      viewportHeight: 120,
      visibleColumnIds: new Set(['core.modified']),
      columnWidths: [{ columnId: 'core.name', width: 310 }],
      cursorIndex: 0,
      selectedEntryIds: new Set(['first']),
      onCursorChange,
    });
    expect(
      [...root.querySelectorAll('.fm-directory-header button')].map((column) =>
        column.textContent?.trim(),
      ),
    ).toEqual(['Name', 'Modified']);
    expect(
      root.querySelector<HTMLElement>('.fm-directory-row:not(.fm-directory-group-row)')?.style
        .gridTemplateColumns,
    ).toContain('310px');
    expect(root.querySelector('.fm-search-result-parent')).toBeNull();
    expect(root.querySelector('.fm-directory-group-toggle')?.getAttribute('title')).toBe(
      '/library/A',
    );
    expect(root.querySelector('.fm-directory-group-toggle')?.getAttribute('aria-label')).toContain(
      '/library/A',
    );
    expect(root.querySelector('.fm-directory-group-row')?.textContent).toContain('/library/A');
    const toggle = root.querySelector<HTMLButtonElement>('.fm-directory-group-toggle');
    const chevron = toggle?.querySelector('.fm-directory-group-chevron');
    expect(chevron?.querySelector('svg')).not.toBeNull();
    expect(toggle?.getAttribute('aria-expanded')).toBe('true');
    expect(root.querySelector('.fm-directory-row.fm-selected-row')?.textContent).toContain(
      'page_000',
    );
    expect(
      root.querySelector<HTMLElement>('.fm-directory-row.fm-grouped-entry')?.style.height,
    ).toBe('20px');
    toggle?.click();
    m.redraw.sync();
    expect(toggle?.getAttribute('aria-expanded')).toBe('false');
    expect(toggle?.querySelector('.fm-directory-group-chevron')).toBe(chevron);
    expect(root.querySelectorAll('.fm-directory-group-row')).toHaveLength(2);
    expect(root.querySelectorAll('.fm-grouped-entry')).toHaveLength(1);
    expect(root.querySelector('.fm-grouped-entry')?.textContent).toContain('report');
    expect(
      root.querySelector('.fm-directory-viewport')?.getAttribute('aria-activedescendant'),
    ).toBeNull();
    toggle?.click();
    m.redraw.sync();
    expect(toggle?.getAttribute('aria-expanded')).toBe('true');
    expect(root.querySelectorAll('.fm-grouped-entry')).toHaveLength(3);
    root.querySelectorAll<HTMLElement>('.fm-grouped-entry')[1]?.click();
    expect(onCursorChange).toHaveBeenCalledWith(1, {
      shiftKey: false,
      ctrlKey: false,
      metaKey: false,
    });
  });

  it('copies the full remote folder URI rather than only its displayed path', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    const originalClipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    try {
      mount({
        state: { type: 'loaded' },
        source: entryArraySource([
          entry({
            location: { providerId: 'sftp', uri: 'sftp://example.test/library/page_000.png' },
            name: 'page_000.png',
          }),
        ]),
        groupByParent: true,
        collapsibleGroups: true,
        groupScope: 'search://local/remote',
      });
      expect(root.querySelector('.fm-directory-group-toggle')?.getAttribute('title')).toBe(
        'sftp://example.test/library',
      );
      root.querySelector<HTMLButtonElement>('.fm-directory-group-copy')?.click();
      await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith('sftp://example.test/library'));
    } finally {
      if (originalClipboard !== undefined) {
        Object.defineProperty(navigator, 'clipboard', originalClipboard);
      } else {
        Reflect.deleteProperty(navigator, 'clipboard');
      }
    }
  });

  it('keeps a large grouped search virtualized', () => {
    const entries = Array.from({ length: 5_000 }, (_, index) =>
      entry({
        id: `page-${index}`,
        name: `page_${index}.png`,
        location: {
          providerId: 'local',
          uri: `file:///library/A/page_${index}.png`,
        },
      }),
    );
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(entries),
      groupByParent: true,
      collapsibleGroups: true,
      groupScope: 'search://local/large',
      viewportHeight: 100,
    });
    expect(root.querySelector('.fm-directory-viewport')?.getAttribute('aria-rowcount')).toBe(
      '5002',
    );
    expect(root.querySelectorAll('.fm-directory-row').length).toBeLessThan(20);
    root.querySelector<HTMLButtonElement>('.fm-directory-group-toggle')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-directory-viewport')?.getAttribute('aria-rowcount')).toBe('2');
    expect(root.querySelectorAll('.fm-grouped-entry')).toHaveLength(0);
  });

  it('uses the pane compact row height for both folder headings and file rows', async () => {
    const computedStyle = globalThis.getComputedStyle.bind(globalThis);
    const compact = vi
      .spyOn(globalThis, 'getComputedStyle')
      .mockImplementation((element, pseudo) => {
        const style = computedStyle(element, pseudo);
        if (
          !(element instanceof HTMLElement) ||
          !element.classList.contains('fm-directory-viewport')
        ) {
          return style;
        }
        const getPropertyValue = style.getPropertyValue.bind(style);
        style.getPropertyValue = (property: string) =>
          property === '--fm-row-height' ? '16px' : getPropertyValue(property);
        return style;
      });
    try {
      mount({
        state: { type: 'loaded' },
        source: entryArraySource([
          entry({
            location: { providerId: 'local', uri: 'file:///library/A/page_000.png' },
            name: 'page_000.png',
          }),
        ]),
        groupByParent: true,
        collapsibleGroups: true,
        groupScope: 'search://local/compact',
      });
      await vi.waitFor(() =>
        expect(root.querySelector<HTMLElement>('.fm-directory-group-row')?.style.height).toBe(
          '16px',
        ),
      );
      expect(root.querySelector<HTMLElement>('.fm-grouped-entry')?.style.height).toBe('16px');
    } finally {
      compact.mockRestore();
    }
  });

  it('collapses every parent-path segment already shown by the previous search result', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({
          name: '01_OPORD 02 (SPARTAN ATK) COM 1(NLD)BDE.docx',
          location: {
            providerId: 'local',
            uri: 'file:///Users/erik/Downloads/01_OPORD%2002%20(SPARTAN%20ATK)%20COM%201(NLD)BDE.docx',
          },
        }),
        entry({
          name: '26100614010_MijnDossier-#01-Patientinformatie_30-07-2025_15-12.pdf',
          location: {
            providerId: 'local',
            uri: 'file:///Users/erik/Downloads/medilibra/Evi%20Vullings/2022-03%20Catharina/26100614010_MijnDossier-%2301-Patientinformatie_30-07-2025_15-12.pdf',
          },
        }),
        entry({
          name: '26100614010_MijnDossier-#02-Afspraken_30-07-2025_15-12.pdf',
          location: {
            providerId: 'local',
            uri: 'file:///Users/erik/Downloads/medilibra/Evi%20Vullings/2022-03%20Catharina/26100614010_MijnDossier-%2302-Afspraken_30-07-2025_15-12.pdf',
          },
        }),
      ]),
      showFullPath: true,
    });

    expect(
      [...root.querySelectorAll('.fm-search-result-parent')].map((path) => path.textContent),
    ).toEqual(['~/Downloads', '. /medilibra/Evi Vullings/2022-03 Catharina', '. . . .']);
  });

  it('separates a matching directory name from its parent path', () => {
    const { extension: _extension, ...directory } = entry({
      kind: 'directory',
      name: 'Reports',
      location: { providerId: 'local', uri: 'file:///Users/erik/Documents/Reports' },
    });
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([directory]),
      showFullPath: true,
    });

    expect(root.querySelector('.fm-search-result-name')?.textContent).toBe('Reports');
    expect(root.querySelector('.fm-search-result-parent')?.textContent).toBe('~/Documents');
  });

  it('moves the cursor to a clicked row', () => {
    const onCursorChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'entry-1' }),
        entry({ id: 'entry-2', name: 'second.txt' }),
      ]),
      cursorIndex: 0,
      onCursorChange,
    });

    root.querySelectorAll<HTMLElement>('.fm-directory-row')[1]?.click();

    expect(onCursorChange).toHaveBeenCalledWith(1, {
      shiftKey: false,
      ctrlKey: false,
      metaKey: false,
    });
  });

  it('does not scroll when a clicked row is already visible', () => {
    const entries = Array.from({ length: 10 }, (_, index) =>
      entry({ id: `entry-${index}`, name: `entry-${index}.txt` }),
    );
    let cursorIndex: number | undefined;
    m.mount(root, {
      view: () =>
        m(DirectoryTable, {
          state: { type: 'loaded' },
          source: entryArraySource(entries),
          ...(cursorIndex === undefined ? {} : { cursorIndex }),
          viewportHeight: 120,
          onCursorChange: (index) => {
            cursorIndex = index;
          },
        }),
    });

    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    root.querySelectorAll<HTMLElement>('.fm-directory-row')[2]?.click();
    m.redraw.sync();

    expect(grid?.scrollTop).toBe(0);
  });

  it('activates a double-clicked row', () => {
    const onActivate = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      onActivate,
    });

    root
      .querySelector<HTMLElement>('.fm-directory-row')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));

    expect(onActivate).toHaveBeenCalledWith(0);
  });

  it('reports pointer and keyboard context-menu requests for the current row', () => {
    const onContextMenu = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      cursorIndex: 0,
      onContextMenu,
    });

    root
      .querySelector<HTMLElement>('.fm-directory-row')
      ?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 40, clientY: 50 }));
    root
      .querySelector<HTMLElement>('[role="grid"]')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ContextMenu', bubbles: true }));

    expect(onContextMenu.mock.calls[0]).toEqual([0, 40, 50]);
    expect(onContextMenu.mock.calls[1]?.[0]).toBe(0);
  });

  it('fills its container when no explicit viewport height is supplied', () => {
    mount({ state: { type: 'loaded' }, source: entryArraySource([entry()]) });

    expect(root.querySelector<HTMLElement>('.fm-directory-table')?.style.height).toBe('100%');
  });

  it('renders semantic columns and a hidden icon and a symlink icon indicator', () => {
    mount({
      state: { type: 'loaded' },
      showGitStatusColumn: true,
      source: entryArraySource([
        entry({ hidden: true }),
        entry({
          id: 'entry-2',
          name: 'current',
          kind: 'symlink',
        }),
      ]),
      viewportHeight: 120,
    });

    const grid = root.querySelector('[role="grid"]');
    expect(grid?.getAttribute('aria-colcount')).toBe('5');
    expect(root.querySelectorAll('[role="columnheader"]')).toHaveLength(5);
    expect(root.querySelectorAll('[role="row"]')).toHaveLength(3);
    expect(root.querySelector('[aria-label="Hidden entry"]')).not.toBeNull();
    expect(root.querySelector('[aria-label="Link entry"]')).not.toBeNull();
    expect(root.querySelector('.fm-entry-symlink-indicator svg')?.getAttribute('class')).toContain(
      'fm-icon-link',
    );
    expect(root.textContent).not.toContain('Link');
    expect(root.querySelector('.fm-hidden-entry')).not.toBeNull();
  });

  it('leaves the extension blank for directories and uses two dashes when no size is known', () => {
    const { extension: _extension, size: _size, ...directory } = entry({ kind: 'directory' });
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([directory]),
    });

    const row = root.querySelector('.fm-directory-row');
    expect(row?.querySelector('.fm-directory-type')?.textContent).toBe('');
    expect(row?.querySelector('.fm-directory-size')?.textContent).toBe('--');
  });

  it('shows file extensions only in Ext while preserving directory and dotfile names', () => {
    const { extension: _extension, ...directory } = entry({
      id: 'folder',
      name: 'folder.txt',
      kind: 'directory',
    });
    const { extension: _inferredExtension, ...inferred } = entry({
      id: 'inferred',
      name: 'inferred.md',
    });
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'report', name: 'report.txt', extension: 'txt' }),
        entry({ id: 'archive', name: 'archive.tar.gz', extension: 'gz' }),
        inferred,
        directory,
        entry({ id: 'dotfile', name: '.env', extension: 'env' }),
      ]),
      visibleColumnIds: new Set(['core.extension']),
      viewportHeight: 160,
    });

    const rows = [...root.querySelectorAll('.fm-directory-row')];
    expect(rows.map((row) => row.querySelector('.fm-entry-name')?.textContent)).toEqual([
      'report',
      'archive.tar',
      'inferred',
      'folder.txt',
      '.env',
    ]);
    expect(rows.map((row) => row.querySelector('.fm-directory-type')?.textContent)).toEqual([
      'txt',
      'gz',
      'md',
      '',
      'env',
    ]);
  });

  it('keeps the extension in Name when the Ext column is hidden', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry({ name: 'report.txt', extension: 'txt' })]),
      visibleColumnIds: new Set(['core.size']),
    });

    expect(root.querySelector('.fm-entry-name')?.textContent).toBe('report.txt');
  });

  it('shows a directory size once one has been computed (task 0071 Ctrl+.)', () => {
    const { extension: _extension, ...directory } = entry({ kind: 'directory', size: 1_024 });
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([directory]),
    });

    const row = root.querySelector('.fm-directory-row');
    expect(row?.querySelector('.fm-directory-size')?.textContent).toBe('1 K');
  });

  it('leaves parent and link metadata columns empty', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry({ id: 'fm:parent:/folder', name: '..', kind: 'directory' }),
        entry({ id: 'link', name: 'OneDrive', kind: 'symlink', size: Number.NaN }),
      ]),
    });

    const rows = root.querySelectorAll('.fm-directory-row');
    expect(rows[0]?.querySelector('.fm-directory-size')?.textContent).toBe('');
    expect(rows[0]?.querySelector('.fm-directory-modified')?.textContent).toBe('');
    expect(rows[1]?.querySelector('.fm-directory-size')?.textContent).toBe('');
    expect(rows[1]?.querySelector('.fm-directory-type')?.textContent).toBe('');
  });

  it.each([1_000, 10_000, 100_000])(
    'keeps the mounted row count bounded for %i materialized entries',
    (entryCount) => {
      const entries = Array.from({ length: entryCount }, (_, index) =>
        entry({
          id: `real-${index}`,
          name: `real-${index}.txt`,
          location: { providerId: 'file', uri: `mock:///real-${index}.txt` },
        }),
      );
      mount({
        state: { type: 'loaded' },
        source: entryArraySource(entries),
        viewportHeight: 120,
      });

      expect(root.querySelectorAll('.fm-directory-row').length).toBeLessThanOrEqual(10);
    },
  );

  it('keeps the mounted row count bounded while scrolling a lazy million-entry source', () => {
    const generated = createGeneratedDirectory(1_000_000, 24);
    mount({
      state: { type: 'loaded' },
      source: {
        length: generated.totalEntries,
        entryAt: (index) => generated.page(index, 1)[0],
      },
      viewportHeight: 120,
    });
    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    if (grid === null) {
      throw new Error('directory grid was not rendered');
    }

    grid.scrollTop = 15_000_000;
    grid.dispatchEvent(new Event('scroll'));
    m.redraw.sync();

    expect(root.querySelectorAll('.fm-directory-row').length).toBeLessThanOrEqual(10);
    expect(root.textContent).toContain('generated-0749999');
  });

  it('keeps a row DOM node when its stable entry id is patched', () => {
    let source = entryArraySource([entry()]);
    m.mount(root, { view: () => m(DirectoryTable, { state: { type: 'loaded' }, source }) });
    const originalRow = root.querySelector('.fm-directory-row');

    source = entryArraySource([entry({ name: 'renamed.txt' })]);
    m.redraw.sync();

    expect(root.querySelector('.fm-directory-row')).toBe(originalRow);
    expect(originalRow?.querySelector('.fm-entry-name')?.textContent).toBe('renamed');
    expect(originalRow?.querySelector('.fm-directory-type')?.textContent).toBe('txt');
  });

  it('remeasures its viewport after a sibling info bar changes the post-layout height', async () => {
    mount({ state: { type: 'loaded' }, source: entryArraySource([entry()]) });
    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    if (grid === null) throw new Error('directory grid was not rendered');

    Object.defineProperty(grid, 'clientHeight', { configurable: true, value: 300 });
    m.redraw.sync();
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();
    expect(root.querySelector<HTMLElement>('.fm-directory-body')?.style.height).toBe('300px');

    let measurements = 0;
    Object.defineProperty(grid, 'clientHeight', {
      configurable: true,
      get: () => (measurements++ === 0 ? 300 : 278),
    });
    const redraw = vi.spyOn(m, 'redraw');
    m.redraw.sync();
    expect(redraw).toHaveBeenCalledOnce();
    redraw.mockRestore();

    await vi.waitFor(() =>
      expect(root.querySelector<HTMLElement>('.fm-directory-body')?.style.height).toBe('278px'),
    );
  });

  it('requests another page when scrolling reaches the loaded end', () => {
    const onEndReached = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry()]),
      viewportHeight: 120,
      onEndReached,
    });
    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    if (grid === null) {
      throw new Error('directory grid was not rendered');
    }
    Object.defineProperties(grid, {
      clientHeight: { value: 120 },
      scrollHeight: { value: 120 },
      scrollTop: { value: 0, writable: true },
    });

    grid.dispatchEvent(new Event('scroll'));

    expect(onEndReached).toHaveBeenCalledOnce();
  });

  it('requests more data as soon as the visible window reaches unloaded entries, before the physical scroll bottom', () => {
    const onEndReached = vi.fn();
    const loaded = [entry({ id: 'entry-0', name: 'entry-0.txt' })];
    mount({
      state: { type: 'loaded' },
      // Only one entry is loaded, but the source reports a much larger real total (as the
      // backend does via `totalKnownEntries`), so the very first render's window already spans
      // unloaded indices — that gap must trigger a fetch immediately, not only once physically
      // scrolled all the way to the (much further away) bottom of the full virtual list.
      source: entryArraySource(loaded, 10_000),
      viewportHeight: 120,
      onEndReached,
    });

    expect(onEndReached).toHaveBeenCalled();
  });

  it('prefetches before the visible window reaches an unloaded gap', () => {
    const onEndReached = vi.fn();
    const loaded = Array.from({ length: 20 }, (_, index) =>
      entry({ id: `entry-${index}`, name: `entry-${index}.txt` }),
    );
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(loaded, 100),
      viewportHeight: 120,
      onEndReached,
    });
    expect(onEndReached).not.toHaveBeenCalled();

    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    if (grid === null) throw new Error('directory grid was not rendered');
    Object.defineProperties(grid, {
      clientHeight: { value: 120 },
      scrollHeight: { value: 2_000 },
      scrollTop: { value: 160, writable: true },
    });

    grid.dispatchEvent(new Event('scroll'));
    m.redraw.sync();

    expect(root.querySelectorAll('.fm-directory-row')).not.toHaveLength(0);
    expect(onEndReached).toHaveBeenCalledOnce();
  });

  it('announces and scrolls a cursor supplied by the navigation layer', () => {
    const entries = Array.from({ length: 100 }, (_, index) =>
      entry({ id: `entry-${index}`, name: `entry-${index}.txt` }),
    );
    let cursorIndex = 0;
    m.mount(root, {
      view: () =>
        m(DirectoryTable, {
          state: { type: 'loaded' },
          source: entryArraySource(entries),
          cursorIndex,
          viewportHeight: 120,
        }),
    });

    cursorIndex = 50;
    m.redraw.sync();

    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    expect(grid?.getAttribute('aria-activedescendant')).toMatch(/^fm-directory-row-/);
    expect(root.querySelector('[aria-live="polite"]')?.textContent).toContain(
      'Focused entry-50.txt',
    );
    expect(grid?.scrollTop).toBeGreaterThan(0);
  });

  it('scrolls to the cursor when navigation replaces the directory at the same index and size', () => {
    let entries = Array.from({ length: 100 }, (_, index) =>
      entry({ id: `child-${index}`, name: `child-${index}.txt` }),
    );
    let centerCursor = false;
    m.mount(root, {
      view: () =>
        m(DirectoryTable, {
          state: { type: 'loaded' },
          source: entryArraySource(entries),
          cursorIndex: 50,
          centerCursor,
          viewportHeight: 120,
        }),
    });
    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    if (grid === null) throw new Error('directory grid was not rendered');
    let appliedScrollTop = grid.scrollTop;
    let clampNextScroll = false;
    Object.defineProperty(grid, 'scrollTop', {
      configurable: true,
      get: () => appliedScrollTop,
      set: (next: number) => {
        if (clampNextScroll) {
          clampNextScroll = false;
          return;
        }
        appliedScrollTop = next;
      },
    });
    grid.scrollTop = 0;
    grid.dispatchEvent(new Event('scroll'));

    entries = Array.from({ length: 100 }, (_, index) =>
      entry({ id: `parent-${index}`, name: `parent-${index}.txt` }),
    );
    centerCursor = true;
    // WKWebView clamps this pre-patch write against the old directory's shorter content height.
    // The component must retry after Mithril has rendered the replacement directory.
    clampNextScroll = true;
    m.redraw.sync();

    expect(grid.scrollTop).toBe(950);
  });

  it('re-scrolls to a pinned cursor once the source grows, even though the cursor index itself is unchanged', () => {
    // Regression test: `moveCursorTo`/edge:'last' can land the cursor on an index that
    // exceeds what's loaded so far (the source reports its eventual total via
    // `totalKnownEntries` before every page has arrived). The first sync clamps the
    // scroll target to whatever was available; once later pages arrive the entryCount
    // grows but `cursorIndex` never changes again, so tracking cursorIndex alone would
    // never trigger a re-sync, permanently stranding the viewport short of the real
    // last entry (visually appearing unscrolled, even though the cursor is logically
    // correct).
    const entries = Array.from({ length: 500 }, (_, index) =>
      entry({ id: `entry-${index}`, name: `entry-${index}.txt` }),
    );
    let loadedCount = 60;
    m.mount(root, {
      view: () =>
        m(DirectoryTable, {
          state: { type: 'loaded' },
          source: entryArraySource(entries.slice(0, loadedCount), loadedCount),
          cursorIndex: 459,
          viewportHeight: 120,
        }),
    });

    expect(root.querySelector('.fm-cursor-row')).toBeNull();

    loadedCount = 500;
    m.redraw.sync();

    const grid = root.querySelector<HTMLElement>('[role="grid"]');
    expect(root.querySelector('[aria-live="polite"]')?.textContent).toContain(
      'Focused entry-459.txt',
    );
    expect(root.querySelector('.fm-cursor-row .fm-entry-name')?.textContent).toBe('entry-459');
    expect(grid?.scrollTop).toBeGreaterThan(8_000);
  });
});
