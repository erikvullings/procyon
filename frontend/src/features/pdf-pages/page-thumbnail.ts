import m, { type FactoryComponent } from 'mithril';
import { type PDFDocumentProxy, renderPdfPageToCanvas } from '../preview/pdf-preview';

/** Side of the square a page picture is fitted into, so a quarter turn still fits. */
export const THUMBNAIL_SIZE = 96;

/** A small picture of one page, drawn when its row first appears. */
export const PageThumbnail: FactoryComponent<{
  readonly document: PDFDocumentProxy;
  readonly page: number;
  readonly rotate: number;
}> = () => ({
  view: ({ attrs }) =>
    m(
      'span.fm-pdf-thumbnail',
      { 'aria-hidden': 'true' },
      m('canvas', {
        style: { transform: `rotate(${attrs.rotate}deg)` },
        oncreate: ({ dom }: m.VnodeDOM) => {
          // A page that cannot be drawn stays blank; its number still identifies it.
          renderPdfPageToCanvas(
            attrs.document,
            attrs.page,
            dom as HTMLCanvasElement,
            THUMBNAIL_SIZE,
            THUMBNAIL_SIZE,
            1,
            false,
          ).catch(() => undefined);
        },
      }),
    ),
});
