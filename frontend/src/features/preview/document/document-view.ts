import m, { type Component } from 'mithril';
import type { FileViewerDocument } from './document-loader';
import { FontSpecimen } from './font-specimen';
import './document-preview.css';

export interface DocumentViewAttrs {
  readonly document: FileViewerDocument;
}

function body(document: FileViewerDocument): m.Children {
  switch (document.type) {
    case 'font':
      return m(FontSpecimen, { info: document.info, bytes: document.bytes });
  }
}

export const DocumentView: Component<DocumentViewAttrs> = {
  view: ({ attrs }) =>
    m('.fm-file-viewer-body.fm-document-preview', { tabindex: 0 }, body(attrs.document)),
};
