import m from 'mithril';
import { t } from '../../i18n';
import type { PdfEdit } from '../../models';
import type { PDFDocumentProxy } from '../preview/pdf-preview';
import { PageStrip } from './page-strip';

/** The documents whose page strip is open. */
const openStrips = new WeakSet<PDFDocumentProxy>();

const stripKeys = new WeakMap<PDFDocumentProxy, number>();
let nextStripKey = 0;

/** One strip per document: its scroll position and open dialog never pass to another file. */
function stripKey(document: PDFDocumentProxy): number {
  let key = stripKeys.get(document);
  if (key === undefined) {
    nextStripKey += 1;
    key = nextStripKey;
    stripKeys.set(document, key);
  }
  return key;
}

/** The header button that shows or hides the page strip (task 0537). */
export function pageStripToggle(document: PDFDocumentProxy): m.Vnode {
  const open = openStrips.has(document);
  return m(
    'button.fm-pdf-strip-toggle',
    {
      type: 'button',
      title: t('pdfPages', 'edit'),
      'aria-label': t('pdfPages', 'edit'),
      'aria-pressed': open ? 'true' : 'false',
      onclick: () => {
        if (open) openStrips.delete(document);
        else openStrips.add(document);
      },
    },
    '▤',
  );
}

/** The page view, with the strip beside it when open. The view keeps its place in the tree, so
 * showing the strip does not redraw the page from scratch. */
export function pdfWorkspace(
  body: m.Children,
  {
    content,
    name,
    onSelectPage,
    onSave,
  }: {
    readonly content: {
      readonly document: PDFDocumentProxy;
      readonly currentPage: number;
      readonly editable?: boolean;
      readonly password?: string;
    };
    readonly name: string;
    readonly onSelectPage: (page: number) => void;
    readonly onSave?: (edit: PdfEdit) => Promise<void>;
  },
): m.Vnode {
  const strip =
    content.editable === true && onSave !== undefined && openStrips.has(content.document)
      ? m(PageStrip, {
          key: stripKey(content.document),
          document: content.document,
          name,
          currentPage: content.currentPage,
          ...(content.password === undefined ? {} : { password: content.password }),
          onSelectPage,
          onSave,
        })
      : undefined;
  // In an array of its own: a keyed strip may not be a plain sibling of the unkeyed page view.
  return m('.fm-file-viewer-body.fm-pdf-workspace', [strip === undefined ? [] : [strip], body]);
}
