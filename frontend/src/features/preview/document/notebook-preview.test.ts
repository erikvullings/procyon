import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import { loadLanguage } from '../../editor/editor-language';
import { highlightLine } from '../../editor/line-highlight';
import { resolvePreviewKind } from '../content-preview';
import { inertHtml } from './inert-html';
import { MAX_CELLS, type NotebookCell, type NotebookData, parseNotebook } from './notebook-parser';
import { MAX_COLOURED_LINES, MAX_RENDERED_CHARS, renderNotebook } from './notebook-view';
import { mockEntry, mountPreview } from './test-host';

vi.mock('../../editor/line-highlight', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../editor/line-highlight')>();
  return { highlightLine: vi.fn(actual.highlightLine) };
});

const codeCell = (source: string): NotebookCell => ({
  type: 'code',
  source,
  attachments: new Map(),
  outputs: [],
});
const notebookOf = (cells: readonly NotebookCell[]): NotebookData => ({
  extension: 'py',
  cells,
  truncated: false,
});

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const HOSTILE = [
  '<script>alert(1)</script>',
  '<img src="https://example.com/track.png" alt="remote">',
  '<img src=x onerror="alert(1)">',
  '<a href="https://example.com/">link</a>',
  '<a href="javascript:alert(1)">run</a>',
  '<iframe src="https://example.com"></iframe>',
  '<div style="background:url(https://example.com/a.png)">styled</div>',
  '<style>@import "https://example.com/a.css";</style>',
  '<table background="https://example.com/b.png"><tr><td>cell</td></tr></table>',
  '<video poster="https://example.com/p.png" src="https://example.com/v.mp4"></video>',
  '<input type="image" src="https://example.com/i.png">',
  '<svg><image href="https://example.com/s.png"/></svg>',
].join('');

function remoteOrActive(container: ParentNode): string[] {
  const found: string[] = [];
  for (const element of container.querySelectorAll('*')) {
    if (['script', 'iframe', 'style', 'video', 'input'].includes(element.localName))
      found.push(element.localName);
    for (const { name, value } of element.attributes) {
      if (name.startsWith('on')) found.push(name);
      else if (name !== 'title' && /https?:|javascript:/.test(value))
        found.push(`${name}=${value}`);
    }
  }
  return found;
}

describe('notebook preview', () => {
  it('claims .ipynb', () => {
    expect(resolvePreviewKind(mockEntry('a.ipynb'))).toBe('notebook');
  });

  it('keeps HTML from running, fetching or navigating', () => {
    const container = document.createElement('div');
    container.innerHTML = inertHtml(HOSTILE);
    expect(remoteOrActive(container)).toEqual([]);
    expect(container.textContent).toContain('cell');
    expect(container.textContent).toContain('remote');
  });

  it('keeps inline images and resolves attachments', () => {
    const html = inertHtml(
      '<img src="data:image/png;base64,AAAA"><img src="attachment:a.png">',
      new Map([['a.png', 'data:image/png;base64,BBBB']]),
    );
    expect(html).toContain('AAAA');
    expect(html).toContain('BBBB');
  });

  it('refuses other JSON and caps cells', () => {
    for (const junk of ['', 'null', '[]', '{}', '{"cells":1}', '{"worksheets":[]}']) {
      expect(parseNotebook(junk)).toBeUndefined();
    }
    const many = JSON.stringify({ cells: Array(MAX_CELLS + 1).fill(null) });
    expect(parseNotebook(many)?.truncated).toBe(true);
  });

  it('checks base64 images in linear time and drops their line breaks', () => {
    const image = (data: string) =>
      parseNotebook(
        JSON.stringify({
          cells: [
            {
              cell_type: 'code',
              outputs: [{ output_type: 'display_data', data: { 'image/png': data } }],
            },
          ],
        }),
      )?.cells[0]?.outputs;
    const started = performance.now();
    expect(image(`A${' '.repeat(200_000)}!`)).toEqual([]);
    expect(performance.now() - started).toBeLessThan(1000);
    expect(image('AAAA\nBB==\n')).toEqual([
      { type: 'image', dataUri: 'data:image/png;base64,AAAABB==' },
    ]);
  });

  it('highlights each line once and only within the notebook-wide budget', async () => {
    await loadLanguage('python');
    const spy = vi.mocked(highlightLine);
    spy.mockClear();
    const source = Array<string>(1500).fill('x = 1').join('\n');
    const notebook = notebookOf([codeCell(source), codeCell(source)]);
    m.mount(root, { view: () => renderNotebook(notebook) });
    m.redraw.sync();
    m.redraw.sync();
    expect(spy).toHaveBeenCalledTimes(MAX_COLOURED_LINES);
    expect([...root.querySelectorAll('.fm-notebook-code')].map((pre) => pre.textContent)).toEqual([
      source,
      source,
    ]);
  });

  it('shows Markdown and HTML beyond the render budget as source', () => {
    const html = `<b>bold</b><!--${'x'.repeat(MAX_RENDERED_CHARS * 0.6)}-->`;
    const notebook = notebookOf([
      { ...codeCell(''), outputs: [{ type: 'html', html }] },
      { ...codeCell(''), outputs: [{ type: 'html', html }] },
      { ...codeCell('# Small'), type: 'markdown' },
    ]);
    m.mount(root, { view: () => renderNotebook(notebook) });
    expect(root.querySelectorAll('b')).toHaveLength(1);
    expect(root.querySelector('.fm-notebook-output')?.textContent).toContain('<b>bold</b>');
    expect(root.querySelector('h1')?.textContent).toContain('Small');
  });

  it('renders cells and stored outputs', async () => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), 'Workbook.ipynb');
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelectorAll('.fm-notebook-cell')).toHaveLength(2);
    });
    expect(root.querySelector('h1')?.textContent).toContain('Specimen notebook');
    expect(root.querySelector('.fm-notebook-code')?.textContent).toBe('print("hello")\n2 + 2');
    expect(root.querySelector('.fm-notebook-output')?.textContent).toBe('hello\n');
    expect(root.querySelector('img')?.getAttribute('src')).toMatch(/^data:image\/png;base64,/);
    expect(root.querySelector('table')?.textContent).toContain('four');
    expect(remoteOrActive(root.querySelector('.fm-document-preview') as Element)).toEqual([]);
    controller.dispose();
  });
});
