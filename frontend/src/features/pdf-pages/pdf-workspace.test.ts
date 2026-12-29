import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PDFDocumentProxy } from '../preview/pdf-preview';
import { pageStripToggle, pdfWorkspace } from './pdf-workspace';

vi.mock('../preview/pdf-preview', () => ({
  renderPdfPageToCanvas: vi.fn(() => Promise.resolve()),
}));

describe('PDF workspace', () => {
  const root = document.createElement('div');
  afterEach(() => m.mount(root, null));

  function mount(editable: boolean): void {
    const document_ = {
      numPages: 2,
      getMetadata: () => Promise.resolve({ info: {} }),
    } as unknown as PDFDocumentProxy;
    m.mount(root, {
      view: () => [
        pageStripToggle(document_),
        pdfWorkspace(m('.page', 'view'), {
          content: { document: document_, currentPage: 1, editable },
          name: 'scan.pdf',
          onSelectPage: () => undefined,
          onSave: () => Promise.resolve(),
        }),
      ],
    });
  }

  const toggle = (): void => {
    root.querySelector<HTMLButtonElement>('button[aria-label="Edit pages"]')?.click();
    m.redraw.sync();
  };

  it('shows the page strip on demand without replacing the page view', () => {
    mount(true);
    const page = root.querySelector('.page');
    expect(root.querySelector('[role="listbox"]')).toBeNull();

    toggle();
    expect(root.querySelectorAll('[role="option"]')).toHaveLength(2);
    expect(root.querySelector('.page')).toBe(page);

    toggle();
    expect(root.querySelector('[role="listbox"]')).toBeNull();
  });

  it('starts a fresh strip for another document', () => {
    const documents = [1, 2].map(
      () =>
        ({
          numPages: 2,
          getMetadata: () => Promise.resolve({ info: {} }),
        }) as unknown as PDFDocumentProxy,
    );
    let shown = documents[0] as PDFDocumentProxy;
    m.mount(root, {
      view: () => [
        pageStripToggle(shown),
        pdfWorkspace(m('.page', 'view'), {
          content: { document: shown, currentPage: 1, editable: true },
          name: 'scan.pdf',
          onSelectPage: () => undefined,
          onSave: () => Promise.resolve(),
        }),
      ],
    });
    const show = (index: number): void => {
      shown = documents[index] as PDFDocumentProxy;
      m.redraw.sync();
    };
    toggle();
    show(1);
    toggle();
    const second = root.querySelector('[role="listbox"]');

    // Both strips are open, as with two viewer tabs.
    show(0);

    expect(root.querySelector('[role="listbox"]')).not.toBeNull();
    expect(root.querySelector('[role="listbox"]')).not.toBe(second);
  });

  it('offers no strip for a converted presentation', () => {
    mount(false);
    toggle();

    expect(root.querySelector('[role="listbox"]')).toBeNull();
  });
});
