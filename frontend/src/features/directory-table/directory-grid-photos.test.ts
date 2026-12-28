import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { EntrySummary } from '../../models';
import { DirectoryGrid, type DirectoryGridAttrs } from './directory-grid';
import { entryArraySource } from './directory-table';
import type { ThumbnailLoader } from './thumbnail-loader';

let root: HTMLElement;

function entry(name: string, kind: EntrySummary['kind'] = 'file'): EntrySummary {
  const extension = name.includes('.') ? name.slice(name.lastIndexOf('.') + 1) : undefined;
  return {
    id: name,
    location: { providerId: 'file', uri: `mock:///${name}` },
    name,
    kind,
    size: 1_024,
    modifiedAt: '2026-07-30T12:00:00.000Z',
    hidden: false,
    readOnly: false,
    ...(extension === undefined ? {} : { extension }),
    metadataRevision: 1,
  };
}

function pictures(count: number): EntrySummary[] {
  return Array.from({ length: count }, (_, index) => entry(`p${index}.jpg`));
}

function mount(attrs: DirectoryGridAttrs): void {
  m.mount(root, { view: () => m(DirectoryGrid, attrs) });
}

function photoTiles(): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>('.fm-grid-tile.fm-photo-tile')];
}

function px(value: string): number {
  return Number.parseFloat(value);
}

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const photos = (overrides: Partial<NonNullable<DirectoryGridAttrs['photos']>> = {}) => ({
  rowHeight: 180,
  showOthers: false,
  onChange: vi.fn(),
  ...overrides,
});

describe('DirectoryGrid Photos view (task 0450)', () => {
  it('lays pictures out at their aspect ratio with no captions', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(pictures(5)),
      viewportHeight: 5_000,
      photos: photos(),
    });
    const tiles = photoTiles();
    expect(tiles).toHaveLength(5);
    for (const tile of tiles) {
      expect(px(tile.style.width) / px(tile.style.height)).toBeCloseTo(1.5, 3);
    }
    expect(root.querySelector('.fm-grid-tile-name')).toBeNull();
    expect(root.querySelector('.fm-grid-tile-captions')).toBeNull();
    expect(tiles[0]?.title).toBe('p0.jpg');
  });

  it('hides everything but images and videos, with a count and a toggle', () => {
    const onChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([
        entry('folder', 'directory'),
        entry('a.jpg'),
        entry('notes.txt'),
        entry('clip.mp4'),
        entry('song.mp3'),
      ]),
      photos: photos({ onChange }),
    });
    expect(photoTiles()).toHaveLength(2);
    expect(root.querySelectorAll('.fm-grid-tile')).toHaveLength(2);
    expect(root.querySelector('.fm-photos-others span')?.textContent).toBe('3 other files hidden');

    root.querySelector<HTMLButtonElement>('.fm-photos-others-toggle')?.click();
    expect(onChange).toHaveBeenCalledWith({ rowHeight: 180, showOthers: true });
  });

  it('shows the other files, named, once the toggle is on', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry('a.jpg'), entry('notes.txt')]),
      photos: photos({ showOthers: true }),
    });
    expect(root.querySelectorAll('.fm-grid-tile')).toHaveLength(2);
    expect(photoTiles()).toHaveLength(1);
    expect(
      root.querySelector('.fm-grid-tile:not(.fm-photo-tile) .fm-grid-tile-name'),
    ).not.toBeNull();
    expect(root.querySelector('.fm-photos-others span')?.textContent).toBe('Showing 1 other file');
  });

  it('says so when a folder has no pictures', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry('notes.txt')]),
      photos: photos(),
    });
    expect(photoTiles()).toHaveLength(0);
    expect(root.querySelector('.fm-directory-state')?.textContent).toBe(
      'No pictures or videos in this folder',
    );
  });

  it('reports a row height change from the slider, clamped to the supported range', () => {
    const onChange = vi.fn();
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(pictures(3)),
      photos: photos({ onChange }),
    });
    const slider = root.querySelector<HTMLInputElement>('.fm-photos-row-height input');
    expect(slider?.value).toBe('180');
    if (slider === null) throw new Error('row height slider missing');
    slider.value = '260';
    slider.dispatchEvent(new Event('input'));
    expect(onChange).not.toHaveBeenCalled();
    slider.dispatchEvent(new Event('change'));
    expect(onChange).toHaveBeenCalledWith({ rowHeight: 260, showOthers: false });
  });

  it('renders only the rows in view, and asks for only their thumbnails', () => {
    const thumbnailDataUri = vi.fn().mockReturnValue(undefined);
    const thumbnailLoader = {
      createViewport: () => ({
        beginFrame: vi.fn(),
        thumbnailDataUri,
        endFrame: vi.fn(),
        dispose: vi.fn(),
      }),
    } as unknown as ThumbnailLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(pictures(10_000)),
      viewportHeight: 600,
      photos: photos(),
      thumbnailLoader,
    });
    const rendered = photoTiles().length;
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(60);
    expect(thumbnailDataUri.mock.calls.length).toBe(rendered);
    const content = root.querySelector<HTMLElement>('.fm-directory-grid-content');
    expect(px(content?.style.height ?? '0')).toBeGreaterThan(10_000 * 20);
  });

  it('falls back to the thumbnail size and re-justifies once it is known', () => {
    const thumbnailLoader = {
      createViewport: () => ({
        beginFrame: vi.fn(),
        thumbnailDataUri: vi.fn().mockReturnValue('data:image/jpeg;base64,/9j/4A=='),
        endFrame: vi.fn(),
        dispose: vi.fn(),
      }),
    } as unknown as ThumbnailLoader;
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry('wide.jpg')]),
      photos: photos(),
      thumbnailLoader,
    });
    const before = photoTiles()[0];
    expect(px(before?.style.width ?? '0') / px(before?.style.height ?? '1')).toBeCloseTo(1.5, 3);

    const image = root.querySelector<HTMLImageElement>('img.fm-grid-thumbnail');
    if (image === null) throw new Error('thumbnail missing');
    Object.defineProperty(image, 'naturalWidth', { value: 400 });
    Object.defineProperty(image, 'naturalHeight', { value: 100 });
    image.dispatchEvent(new Event('load'));
    m.redraw.sync();

    const after = photoTiles()[0];
    expect(px(after?.style.width ?? '0') / px(after?.style.height ?? '1')).toBeCloseTo(4, 3);
  });

  it('prefers the dimensions of the picture summary when it has them', () => {
    const summaryLoader = {
      createViewport: () => ({
        beginFrame: vi.fn(),
        summaryFor: () => ({
          location: { providerId: 'file', uri: 'mock:///tall.jpg' },
          width: 100,
          height: 400,
        }),
        endFrame: vi.fn(),
        dispose: vi.fn(),
      }),
    };
    mount({
      state: { type: 'loaded' },
      source: entryArraySource([entry('tall.jpg')]),
      photos: photos(),
      pictureInfo: {
        summaryLoader,
        captionFields: [],
        tooltip: { enabled: false, delayMs: 0, fields: [] },
        formatSettings: {} as never,
      } as unknown as DirectoryGridAttrs['pictureInfo'],
    } as DirectoryGridAttrs);
    m.redraw.sync();
    const tile = photoTiles()[0];
    expect(px(tile?.style.width ?? '0') / px(tile?.style.height ?? '1')).toBeCloseTo(0.25, 3);
  });
});

/** The row that owns a cell or row header through `aria-owns`. */
function owningRow(cell: HTMLElement): HTMLElement | undefined {
  return [...root.querySelectorAll<HTMLElement>('[role="row"]')].find((row) =>
    row.getAttribute('aria-owns')?.split(' ').includes(cell.id),
  );
}

describe('DirectoryGrid accessibility (task 0530)', () => {
  const grid = () => root.querySelector<HTMLElement>('[role="grid"]');
  const cells = () => [...root.querySelectorAll<HTMLElement>('[role="gridcell"]')];

  it('is a grid of rows whose cells are read as name and date', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(pictures(5)),
      viewportHeight: 5_000,
      photos: photos(),
    });
    const rows = [...root.querySelectorAll<HTMLElement>('[role="row"]')];
    expect(rows.length).toBeGreaterThan(0);
    expect(grid()?.getAttribute('aria-rowcount')).toBe(String(rows.length));
    expect(rows.map((row) => row.getAttribute('aria-rowindex'))).toEqual(
      rows.map((_, index) => String(index + 1)),
    );
    expect(cells()).toHaveLength(5);
    for (const [index, cell] of cells().entries()) {
      expect(owningRow(cell)).toBeDefined();
      expect(cell.textContent).toContain(`p${index}.jpg, `);
      expect(cell.textContent).toContain('2026');
    }
  });

  it('prefers the date a picture was taken', () => {
    const summaryLoader = {
      createViewport: () => ({
        beginFrame: vi.fn(),
        summaryFor: () => ({ takenAt: '2019-05-04T10:00:00.000Z' }),
        endFrame: vi.fn(),
        dispose: vi.fn(),
      }),
    } as unknown as NonNullable<DirectoryGridAttrs['pictureInfo']>['summaryLoader'];
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(pictures(1)),
      photos: photos(),
      pictureInfo: { summaryLoader } as NonNullable<DirectoryGridAttrs['pictureInfo']>,
    });
    expect(cells()[0]?.textContent).toContain('2019');
  });

  it('takes keyboard focus and points at the cursor cell', () => {
    mount({
      state: { type: 'loaded' },
      source: entryArraySource(pictures(5)),
      viewportHeight: 5_000,
      cursorIndex: 2,
      photos: photos(),
    });
    expect(grid()?.tabIndex).toBe(0);
    const active = grid()?.getAttribute('aria-activedescendant') ?? '';
    expect(document.getElementById(active)?.textContent).toContain('p2.jpg');
  });

  it('keeps every tile and its picture when tiles change rows', () => {
    const thumbnailLoader = {
      createViewport: () => ({
        beginFrame: vi.fn(),
        thumbnailDataUri: () => 'data:image/png;base64,AAAA',
        endFrame: vi.fn(),
        dispose: vi.fn(),
      }),
    } as unknown as NonNullable<DirectoryGridAttrs['thumbnailLoader']>;
    const source = entryArraySource(pictures(12));
    for (const view of [{}, { photoMode: true }, { photos: photos() }]) {
      let width = 1_000;
      const clientWidth = vi
        .spyOn(HTMLElement.prototype, 'clientWidth', 'get')
        .mockImplementation(() => width);
      mount({
        state: { type: 'loaded' },
        source,
        viewportHeight: 5_000,
        thumbnailLoader,
        ...view,
      });
      m.redraw.sync();
      const before = cells();
      const images = before.map((cell) => cell.querySelector('img'));
      const rowsBefore = before.map((cell) => owningRow(cell)?.getAttribute('aria-rowindex'));

      width = 300;
      m.redraw.sync();

      expect(before).toHaveLength(12);
      expect(before.map((cell) => owningRow(cell)?.getAttribute('aria-rowindex'))).not.toEqual(
        rowsBefore,
      );
      for (const [index, cell] of cells().entries()) {
        expect(cell).toBe(before[index]);
        expect(cell.querySelector('img')).toBe(images[index]);
      }
      clientWidth.mockRestore();
      m.mount(root, null);
    }
  });

  it('keeps the plain and timeline grids as grids of rows too', () => {
    for (const photoMode of [false, true]) {
      mount({
        state: { type: 'loaded' },
        source: entryArraySource(pictures(5)),
        viewportHeight: 5_000,
        photoMode,
      });
      for (const cell of cells()) {
        expect(owningRow(cell)).toBeDefined();
      }
      expect(cells()).toHaveLength(5);
      for (const header of root.querySelectorAll('[role="rowheader"]')) {
        expect(owningRow(header as HTMLElement)).toBeDefined();
      }
      m.mount(root, null);
    }
  });
});
