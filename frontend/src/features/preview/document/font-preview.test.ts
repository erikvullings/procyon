import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import type { EntrySummary } from '../../../models';
import { resolvePreviewKind } from '../content-preview';
import { createFileViewerController, type FileViewerState } from '../file-viewer-controller';
import { loadDocument } from './document-loader';
import { DocumentView } from './document-view';
import { SPECIMEN_SIZES } from './font-specimen';

const entry: EntrySummary = {
  id: 'specimen',
  location: { providerId: 'file', uri: 'mock:///Applications/Wordmark.ttf' },
  name: 'Wordmark.ttf',
  kind: 'file',
  hidden: false,
  readOnly: false,
  metadataRevision: 1,
};

let root: HTMLElement;
const added = new Set<unknown>();

beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
  vi.stubGlobal(
    'FontFace',
    class {
      load(): Promise<this> {
        return Promise.resolve(this);
      }
    },
  );
  Object.defineProperty(document, 'fonts', {
    configurable: true,
    value: {
      add: (face: unknown) => added.add(face),
      delete: (face: unknown) => added.delete(face),
    },
  });
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.unstubAllGlobals();
});

describe('font preview', () => {
  it.each(['a.ttf', 'a.OTF', 'a.woff', 'a.woff2'])('claims %s', (name) => {
    expect(resolvePreviewKind({ ...entry, name })).toBe('font');
  });

  it('opens the mock font in the viewer', async () => {
    let state: FileViewerState | undefined;
    const controller = createFileViewerController({
      client: new MockFileManagerClient(),
      entry,
      update: (next) => {
        state = next;
      },
    });
    await vi.waitFor(() => expect(state?.status).toBe('ready'));
    expect(state).toMatchObject({
      content: { kind: 'document', document: { type: 'font', info: { family: 'Procyon Test' } } },
    });
    controller.dispose();
  });

  it('shows names, every sample size and the glyphs, and unloads the face', async () => {
    const loaded = await loadDocument(
      new MockFileManagerClient(),
      entry,
      'font',
      new AbortController().signal,
    );
    m.mount(root, {
      view: () =>
        m(DocumentView, {
          document: loaded,
          actions: { onUnlock: vi.fn(), onShowSource: vi.fn() },
        }),
    });
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelectorAll('.fm-font-sample')).toHaveLength(SPECIMEN_SIZES.length);
    });
    expect(root.textContent).toContain('Procyon Test');
    expect(root.querySelectorAll('.fm-font-glyph')).toHaveLength(4);
    expect(added.size).toBe(1);
    m.mount(root, null);
    expect(added.size).toBe(0);
  });
});
