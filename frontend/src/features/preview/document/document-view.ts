import m, { type Component } from 'mithril';
import { CertificateView } from './certificate-view';
import type { DocumentActions, FileViewerDocument } from './document-loader';
import { FontSpecimen } from './font-specimen';
import './document-preview.css';

export interface DocumentViewAttrs {
  readonly document: FileViewerDocument;
  readonly actions: DocumentActions;
}

function body({ document, actions }: DocumentViewAttrs): m.Children {
  switch (document.type) {
    case 'font':
      return m(FontSpecimen, { info: document.info, bytes: document.bytes });
    case 'certificate':
      return m(CertificateView, { file: document.file, onUnlock: actions.onUnlock });
  }
}

export const DocumentView: Component<DocumentViewAttrs> = {
  view: ({ attrs }) => m('.fm-file-viewer-body.fm-document-preview', { tabindex: 0 }, body(attrs)),
};
