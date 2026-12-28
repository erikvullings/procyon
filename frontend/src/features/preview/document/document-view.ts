import m, { type Component } from 'mithril';
import { t } from '../../../i18n';
import { renderCalendar } from './calendar-view';
import { CertificateView } from './certificate-view';
import type { DocumentActions, FileViewerDocument } from './document-loader';
import { renderExecutable } from './executable-view';
import { FontSpecimen } from './font-specimen';
import { MailView } from './mail-view';
import { ModelView } from './model-view';
import { renderNotebook } from './notebook-view';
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
    case 'mail':
      return m(MailView, {
        mail: document.mail,
        attachmentsRoot: document.attachmentsRoot,
        ...(actions.onBrowseAttachments === undefined
          ? {}
          : { onBrowseAttachments: actions.onBrowseAttachments }),
      });
    case 'executable':
      return renderExecutable(document.info);
    case 'model':
      return m(ModelView, { format: document.format, bytes: document.bytes });
    case 'calendar':
      return renderCalendar(document.data);
    case 'notebook':
      return document.data === undefined
        ? m('p.fm-document-note', t('documentPreview', 'notebookUnsupported'))
        : renderNotebook(document.data);
  }
}

/** The documents that are text files offer their source. A certificate file without any
 * certificate does too, unless it holds a private key: it may be a public key or a request. */
function offersSource(document: FileViewerDocument): boolean {
  if (document.type === 'certificate') {
    const { file } = document;
    return file.certificates.length === 0 && !file.hasPrivateKey && file.password === 'notNeeded';
  }
  if (document.type === 'executable') return !document.folder;
  return document.type !== 'font' && document.type !== 'mail';
}

export const DocumentView: Component<DocumentViewAttrs> = {
  view: ({ attrs }) =>
    m('.fm-file-viewer-body.fm-document-preview', { tabindex: 0 }, [
      offersSource(attrs.document)
        ? m(
            'button.fm-document-source',
            { type: 'button', onclick: attrs.actions.onShowSource },
            t('documentPreview', 'showSource'),
          )
        : undefined,
      body(attrs),
    ]),
};
