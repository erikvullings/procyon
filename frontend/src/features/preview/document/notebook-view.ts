/** Notebook cells and their stored outputs (task 0520). */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../../i18n';
import { activeTheme } from '../../../themes/active-theme';
import { editableLanguageForExtension, loadedLanguage } from '../../editor/editor-language';
import { highlightLine, type TokenSpan } from '../../editor/line-highlight';
import { safeMarkdownHtml } from '../../editor/markdown-preview';
import { bytesToDataUri } from '../content-preview';
import { sanitizeEpubSvg } from '../epub-preview';
import { inertHtml } from './inert-html';
import {
  clipped,
  type NotebookCell,
  type NotebookData,
  type NotebookOutput,
} from './notebook-parser';

/** Code lines coloured in one notebook; the rest stay plain. */
export const MAX_COLOURED_LINES = 2000;
/** Characters of Markdown, HTML and SVG rendered in one notebook; the rest is shown as source. */
export const MAX_RENDERED_CHARS = 2_000_000;

/** What of a notebook is coloured and rendered, decided once so that redraws agree. */
interface Plan {
  readonly colouredLines: ReadonlyMap<NotebookCell, number>;
  readonly rendered: ReadonlySet<NotebookCell | NotebookOutput>;
}

const plans = new WeakMap<NotebookData, Plan>();

function richLength(output: NotebookOutput): number | undefined {
  switch (output.type) {
    case 'markdown':
      return output.text.length;
    case 'html':
      return output.html.length;
    case 'svg':
      return output.svg.length;
    default:
      return undefined;
  }
}

function planFor(notebook: NotebookData): Plan {
  const known = plans.get(notebook);
  if (known !== undefined) return known;
  const colouredLines = new Map<NotebookCell, number>();
  const rendered = new Set<NotebookCell | NotebookOutput>();
  let lines = MAX_COLOURED_LINES;
  let chars = MAX_RENDERED_CHARS;
  const render = (item: NotebookCell | NotebookOutput, length: number): void => {
    if (length > chars) return;
    chars -= length;
    rendered.add(item);
  };
  for (const cell of notebook.cells) {
    if (cell.type === 'markdown') render(cell, cell.source.length);
    if (cell.type !== 'code') continue;
    let count = 0;
    for (let at = 0; count < lines && at !== -1; count += 1) {
      const end = cell.source.indexOf('\n', at);
      at = end === -1 ? -1 : end + 1;
    }
    colouredLines.set(cell, count);
    lines -= count;
    for (const output of cell.outputs) {
      const length = richLength(output);
      if (length !== undefined) render(output, length);
    }
  }
  const plan = { colouredLines, rendered };
  plans.set(notebook, plan);
  return plan;
}

interface Highlighted {
  /** False while the parser was still loading, so the spans are plain. */
  readonly complete: boolean;
  readonly lines: readonly (readonly TokenSpan[])[];
  /** The lines beyond the budget, as one string. */
  readonly rest?: string;
}

/** Spans, not vnodes: colours follow the theme on every redraw. */
const highlighted = new WeakMap<NotebookCell, Highlighted>();

function highlight(cell: NotebookCell, extension: string, count: number): Highlighted {
  const language = editableLanguageForExtension(extension);
  const complete = loadedLanguage(language) !== undefined;
  const known = highlighted.get(cell);
  if (known !== undefined && (known.complete || !complete)) return known;
  const all = cell.source.split('\n');
  const result = {
    complete,
    lines: all.slice(0, count).map((line) => highlightLine(line, language)),
    ...(all.length > count ? { rest: all.slice(count).join('\n') } : {}),
  };
  highlighted.set(cell, result);
  return result;
}

function code(cell: NotebookCell, extension: string, count: number): m.Children {
  const { lines, rest } = highlight(cell, extension, count);
  const { syntax } = activeTheme();
  return [
    lines.map((spans, index) => [
      index === 0 ? undefined : '\n',
      spans.map((span) =>
        span.token === undefined
          ? span.text
          : m('span', { style: { color: syntax[span.token] } }, span.text),
      ),
    ]),
    rest === undefined ? undefined : `${count === 0 ? '' : '\n'}${rest}`,
  ];
}

/** Sanitised HTML, built once: redraws would otherwise sanitise it again. */
const Inert: FactoryComponent<{ readonly build: () => string }> = ({ attrs }) => {
  const html = attrs.build();
  return { view: () => m('.fm-notebook-html.browser-default', m.trust(html)) };
};

function svgDataUri(svg: string): string {
  return bytesToDataUri(new TextEncoder().encode(sanitizeEpubSvg(svg)), 'image/svg+xml');
}

/** Drawn as an image, so it can neither run nor load anything. */
const Svg: FactoryComponent<{ readonly svg: string }> = ({ attrs }) => {
  const src = svgDataUri(attrs.svg);
  return { view: () => m('img', { src, alt: '' }) };
};

const sourceView = (source: string): m.Children => m('pre.fm-notebook-output', clipped(source));

function outputView(output: NotebookOutput, plan: Plan): m.Children {
  switch (output.type) {
    case 'text':
      return m(`pre.fm-notebook-output${output.error ? '.fm-notebook-error' : ''}`, output.text);
    case 'image':
      return m('img', { src: output.dataUri, alt: '' });
    case 'svg':
      return plan.rendered.has(output) ? m(Svg, { svg: output.svg }) : sourceView(output.svg);
    case 'html':
      return plan.rendered.has(output)
        ? m(Inert, { build: () => inertHtml(output.html) })
        : sourceView(output.html);
    case 'markdown':
      return plan.rendered.has(output)
        ? m(Inert, { build: () => inertHtml(safeMarkdownHtml(output.text)) })
        : sourceView(output.text);
  }
}

function cellView(cell: NotebookCell, extension: string, plan: Plan): m.Children {
  if (cell.type === 'markdown') {
    return m(
      'section.fm-notebook-cell',
      plan.rendered.has(cell)
        ? m(Inert, { build: () => inertHtml(safeMarkdownHtml(cell.source), cell.attachments) })
        : m('pre', cell.source),
    );
  }
  if (cell.type === 'raw') return m('section.fm-notebook-cell', m('pre', cell.source));
  return m('section.fm-notebook-cell', [
    m('span.fm-notebook-count', `[${cell.executionCount ?? ' '}]`),
    m('pre.fm-notebook-code', code(cell, extension, plan.colouredLines.get(cell) ?? 0)),
    cell.outputs.map((output) => outputView(output, plan)),
  ]);
}

export function renderNotebook(notebook: NotebookData): m.Children {
  const plan = planFor(notebook);
  return [
    notebook.cells.map((cell) => cellView(cell, notebook.extension, plan)),
    notebook.truncated ? m('p.fm-document-note', t('documentPreview', 'truncated')) : undefined,
  ];
}
