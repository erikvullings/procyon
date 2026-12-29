import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PdfEdit } from '../../models';
import type { PDFDocumentProxy } from '../preview/pdf-preview';
import { PageStrip, type PageStripAttrs, ROW_HEIGHT } from './page-strip';

vi.mock('../preview/pdf-preview', () => ({
  renderPdfPageToCanvas: vi.fn(() => Promise.resolve()),
}));

const pdf = (numPages: number, encrypt?: string): PDFDocumentProxy =>
  ({
    numPages,
    getMetadata: () => Promise.resolve({ info: { EncryptFilterName: encrypt ?? null } }),
  }) as unknown as PDFDocumentProxy;

describe('PDF page strip', () => {
  let root: HTMLElement;
  let saved: PdfEdit[];
  let shown: number[];

  beforeEach(() => {
    root = document.body.appendChild(document.createElement('div'));
    saved = [];
    shown = [];
  });

  afterEach(() => {
    m.mount(root, null);
    root.remove();
  });

  function mount(document_: PDFDocumentProxy, extra: Partial<PageStripAttrs> = {}): void {
    m.mount(root, {
      view: () =>
        m(PageStrip, {
          document: document_,
          name: 'scan.pdf',
          currentPage: 1,
          onSelectPage: (page: number) => shown.push(page),
          onSave: (edit: PdfEdit) => {
            saved.push(edit);
            return Promise.resolve();
          },
          ...extra,
        }),
    });
    m.redraw.sync();
  }

  const list = (): HTMLElement =>
    root.querySelector<HTMLElement>('[role="listbox"]') as HTMLElement;
  const options = (): HTMLElement[] => [...root.querySelectorAll<HTMLElement>('[role="option"]')];
  const labels = (): string[] => options().map((option) => option.textContent ?? '');
  const button = (label: string): HTMLButtonElement =>
    root.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`) as HTMLButtonElement;

  function press(key: string, modifiers: KeyboardEventInit = {}): KeyboardEvent {
    const event = new KeyboardEvent('keydown', {
      key,
      bubbles: true,
      cancelable: true,
      ...modifiers,
    });
    list().dispatchEvent(event);
    m.redraw.sync();
    return event;
  }

  it('draws only the rows near the view of a large document', () => {
    mount(pdf(500));

    expect(options().length).toBeLessThan(20);
    expect(options()[0]?.getAttribute('aria-setsize')).toBe('500');

    list().scrollTop = 200 * ROW_HEIGHT;
    list().dispatchEvent(new Event('scroll'));
    m.redraw.sync();
    expect(labels()).toContain('Page 201');
    // Page 1 stays drawn: it is the active one.
    expect(labels()).not.toContain('Page 2');
  });

  it('reorders, turns and deletes pages from the keyboard alone', () => {
    mount(pdf(3));

    press('ArrowDown', { altKey: true });
    expect(labels()).toEqual(['Page 2', 'Page 1', 'Page 3']);
    press('r');
    expect(options()[1]?.getAttribute('aria-label')).toBe('Page 1, turned 90°');
    press('ArrowDown');
    press('Delete');
    expect(labels()).toEqual(['Page 2', 'Page 1']);
    expect(list().getAttribute('aria-activedescendant')).toBe(options()[1]?.id);
  });

  it('keeps delete keys from reaching the file list behind the viewer', () => {
    mount(pdf(1));
    const outside = vi.fn();
    document.addEventListener('keydown', outside);

    for (const key of ['Delete', 'Backspace', 'F8']) expect(press(key).defaultPrevented).toBe(true);
    button('Delete pages').dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Delete', bubbles: true, cancelable: true }),
    );

    document.removeEventListener('keydown', outside);
    expect(outside).not.toHaveBeenCalled();
  });

  it('keeps the focus: a click does not reach the pane, which would take it away', () => {
    mount(pdf(2));
    const pane = vi.fn();
    root.addEventListener('click', pane);

    options()[1]?.click();

    root.removeEventListener('click', pane);
    expect(pane).not.toHaveBeenCalled();
    expect(list().hasAttribute('data-viewer-focus-target')).toBe(true);
  });

  it('shows a page that is clicked', () => {
    mount(pdf(3));

    options()[2]?.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0 }));
    window.dispatchEvent(new MouseEvent('pointerup'));
    m.redraw.sync();

    expect(shown).toEqual([3]);
    expect(options()[2]?.getAttribute('aria-selected')).toBe('true');
  });

  it('drags the selected page to another place', () => {
    mount(pdf(3));

    options()[0]?.dispatchEvent(
      new MouseEvent('pointerdown', { bubbles: true, button: 0, clientY: 5 }),
    );
    window.dispatchEvent(new MouseEvent('pointermove', { clientY: 2 * ROW_HEIGHT }));
    window.dispatchEvent(new MouseEvent('pointerup', { clientY: 2 * ROW_HEIGHT }));
    m.redraw.sync();

    expect(labels()).toEqual(['Page 2', 'Page 1', 'Page 3']);
  });

  it('remembers the edits when the strip is closed and opened again', () => {
    const document_ = pdf(2);
    mount(document_);
    press('ArrowDown', { altKey: true });
    m.mount(root, null);
    mount(document_);

    expect(labels()).toEqual(['Page 2', 'Page 1']);
  });

  it('saves the arrangement as a new file once something changed', async () => {
    mount(pdf(2));
    expect(button('Save as…').disabled).toBe(true);
    press('r', { shiftKey: true });

    button('Save as…').click();
    m.redraw.sync();
    await vi.waitFor(() => {
      expect(document.querySelector('.modal')).not.toBeNull();
    });
    const confirm = [...document.querySelectorAll<HTMLElement>('.modal button, .modal a')].find(
      (element) => element.textContent === 'Save',
    );
    confirm?.click();

    expect(saved).toEqual([
      {
        action: 'arrange',
        arrangement: [
          { page: 1, rotate: 270 },
          { page: 2, rotate: 0 },
        ],
        name: 'scan-edited.pdf',
      },
    ]);
  });

  it('says that a protected file stays protected', async () => {
    mount(pdf(2, 'Standard'));
    await Promise.resolve();
    press('r');

    button('Save as…').click();
    m.redraw.sync();

    await vi.waitFor(() => {
      expect(document.body.textContent).toContain('keeps the password protection');
    });
  });
});
