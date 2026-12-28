/** Notebook cells and their stored outputs (task 0520). */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../../i18n';
import { activeTheme } from '../../../themes/active-theme';
import { editableLanguageForExtension } from '../../editor/editor-language';
import { highlightLine } from '../../editor/line-highlight';
import { safeMarkdownHtml } from '../../editor/markdown-preview';
import { bytesToDataUri } from '../content-preview';
import { sanitizeEpubSvg } from '../epub-preview';
import { inertHtml } from './inert-html';
import type { NotebookCell, NotebookData, NotebookOutput } from './notebook-parser';

/** Lines beyond this stay uncoloured. */
const MAX_COLOURED_LINES = 2000;

function code(source: string, extension: string): m.Children {
  const language = editableLanguageForExtension(extension);
  const { syntax } = activeTheme();
  return source
    .split('\n')
    .map((line, index) => [
      index === 0 ? undefined : '\n',
      index >= MAX_COLOURED_LINES
        ? line
        : highlightLine(line, language).map((span) =>
            span.token === undefined
              ? span.text
              : m('span', { style: { color: syntax[span.token] } }, span.text),
          ),
    ]);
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

function outputView(output: NotebookOutput): m.Children {
  switch (output.type) {
    case 'text':
      return m(`pre.fm-notebook-output${output.error ? '.fm-notebook-error' : ''}`, output.text);
    case 'image':
      return m('img', { src: output.dataUri, alt: '' });
    case 'svg':
      return m(Svg, { svg: output.svg });
    case 'html':
      return m(Inert, { build: () => inertHtml(output.html) });
    case 'markdown':
      return m(Inert, { build: () => inertHtml(safeMarkdownHtml(output.text)) });
  }
}

function cellView(cell: NotebookCell, extension: string): m.Children {
  if (cell.type === 'markdown') {
    return m(
      'section.fm-notebook-cell',
      m(Inert, { build: () => inertHtml(safeMarkdownHtml(cell.source), cell.attachments) }),
    );
  }
  if (cell.type === 'raw') return m('section.fm-notebook-cell', m('pre', cell.source));
  return m('section.fm-notebook-cell', [
    m('span.fm-notebook-count', `[${cell.executionCount ?? ' '}]`),
    m('pre.fm-notebook-code', code(cell.source, extension)),
    cell.outputs.map(outputView),
  ]);
}

export function renderNotebook(notebook: NotebookData): m.Children {
  return [
    notebook.cells.map((cell) => cellView(cell, notebook.extension)),
    notebook.truncated ? m('p.fm-document-note', t('documentPreview', 'truncated')) : undefined,
  ];
}
