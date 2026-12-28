/** Mounts the viewer's document content for the preview tests. */
import m from 'mithril';

import type { EntrySummary } from '../../../models';
import {
  createFileViewerController,
  type FileViewerClient,
  type FileViewerController,
  type FileViewerState,
} from '../file-viewer-controller';
import { DocumentView } from './document-view';

export function mockEntry(name: string): EntrySummary {
  return {
    id: name,
    location: { providerId: 'file', uri: `mock:///Applications/${name}` },
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

export function mountPreview(
  root: HTMLElement,
  client: FileViewerClient,
  name: string,
  initialQuery?: string,
): {
  readonly controller: FileViewerController;
  readonly state: () => FileViewerState | undefined;
} {
  let state: FileViewerState | undefined;
  const controller = createFileViewerController({
    client,
    entry: mockEntry(name),
    ...(initialQuery === undefined
      ? {}
      : {
          initialSearch: {
            query: initialQuery,
            regex: false,
            caseSensitive: false,
            wholeWord: false,
          },
        }),
    update: (next) => {
      state = next;
      m.redraw();
    },
  });
  m.mount(root, {
    view: () =>
      state?.status === 'ready' && state.content.kind === 'document'
        ? m(DocumentView, {
            document: state.content.document,
            actions: {
              onUnlock: (password) => controller.unlockDocument(password),
              onShowSource: () => controller.showDocumentSource(),
            },
          })
        : null,
  });
  return { controller, state: () => state };
}
