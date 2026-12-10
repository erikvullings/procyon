import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PhotoWriteBackPhoto } from '../../models';
import { INITIAL_PHOTO_WRITE_BACK_STATE, type PhotoWriteBackState } from './photo-write-back-state';
import { PhotoWriteBackView } from './photo-write-back-view';

function photo(change: Partial<PhotoWriteBackPhoto>): PhotoWriteBackPhoto {
  return {
    photo: { providerId: 'mock', uri: 'mock:///p/a.jpg' },
    status: 'ready',
    fields: [{ field: 'description', value: 'A dog' }],
    keptFields: ['tag'],
    alreadyWritten: [],
    warnings: [],
    targetExists: false,
    ...change,
  };
}

const roots: HTMLElement[] = [];
afterEach(() => {
  for (const root of roots) {
    m.mount(root, null);
    root.remove();
  }
  roots.length = 0;
});

function render(state: Partial<PhotoWriteBackState>, descriptionSupported = false) {
  const attrs = {
    state: { ...INITIAL_PHOTO_WRITE_BACK_STATE, phase: 'open' as const, ...state },
    descriptionSupported,
    onOptions: vi.fn(),
    onStart: vi.fn(),
    onClose: vi.fn(),
  };
  const root = document.createElement('div');
  document.body.appendChild(root);
  roots.push(root);
  m.mount(root, { view: () => m(PhotoWriteBackView, attrs) });
  m.redraw.sync();
  return { attrs, root, text: root.textContent ?? '' };
}

describe('photo write-back view', () => {
  it('lists fields to add, kept fields and an i18n refusal reason per photo', () => {
    const { text } = render({
      photos: [photo({}).photo],
      preview: {
        photos: [
          photo({}),
          photo({
            photo: { providerId: 'mock', uri: 'mock:///p/b.cr2' },
            status: 'refused',
            refusal: 'rawNotEmbeddable',
            fields: [],
            keptFields: [],
          }),
        ],
      },
    });
    expect(text).toContain('A dog');
    expect(text).toContain('RAW files cannot be written to.');
    expect(text).toContain('1 to write');
  });

  it('offers the OneDrive description only when supported, and shows the acknowledgement for embedded cloud writes', () => {
    expect(render({}, false).text).not.toContain('OneDrive description');
    expect(render({}, true).text).toContain('OneDrive description');
    const { text, root, attrs } = render({
      options: { ...INITIAL_PHOTO_WRITE_BACK_STATE.options, target: 'embedded' },
      preview: { photos: [photo({ warnings: ['cloudReupload'] })] },
    });
    expect(text).toContain('RAW files are not supported.');
    expect(text).toContain('uploaded again');
    expect(root.querySelector('button.photo-write-back__start[disabled]')).not.toBeNull();
    expect(attrs.onStart).not.toHaveBeenCalled();
  });

  it('shows how many photos were written and which were left out', () => {
    const { text } = render({
      phase: 'started',
      started: 3,
      leftOut: [photo({ status: 'nothingToWrite', fields: [], keptFields: [] })],
    });
    expect(text).toContain('3 photos are being written');
    expect(text).toContain('1 photos left out');
  });
});
