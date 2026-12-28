/**
 * Cells and stored outputs of a Jupyter notebook, nbformat 4 (task 0520). Nothing is executed. The
 * input is untrusted JSON: every value is checked and counts and sizes are capped.
 */

export const MAX_CELLS = 1000;
export const MAX_OUTPUTS = 100;
export const MAX_TEXT_CHARS = 100_000;
/** Largest base64 image or HTML output kept. */
export const MAX_RICH_CHARS = 8 * 1024 * 1024;

export type NotebookOutput =
  | { readonly type: 'text'; readonly text: string; readonly error: boolean }
  | { readonly type: 'image'; readonly dataUri: string }
  | { readonly type: 'svg'; readonly svg: string }
  | { readonly type: 'html'; readonly html: string }
  | { readonly type: 'markdown'; readonly text: string };

export interface NotebookCell {
  readonly type: 'markdown' | 'code' | 'raw';
  readonly source: string;
  readonly executionCount?: number;
  /** Images a Markdown cell refers to as `attachment:name`, as data URIs. */
  readonly attachments: ReadonlyMap<string, string>;
  readonly outputs: readonly NotebookOutput[];
}

export interface NotebookData {
  /** File extension of the kernel's language, such as `py`. */
  readonly extension: string;
  readonly cells: readonly NotebookCell[];
  readonly truncated: boolean;
}

type Json = Readonly<Record<string, unknown>>;

const object = (value: unknown): Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Json) : {};

/** nbformat stores text as a string or as a list of lines. */
function text(value: unknown): string {
  if (typeof value === 'string') return value;
  return Array.isArray(value) ? value.filter((line) => typeof line === 'string').join('') : '';
}

export const clipped = (value: string): string =>
  value.length > MAX_TEXT_CHARS ? `${value.slice(0, MAX_TEXT_CHARS)}\n…` : value;

/** Matched after whitespace is removed: whitespace classes around the padding would backtrack. */
const BASE64 = /^[A-Za-z0-9+/]*={0,2}$/;
const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/gif'] as const;

function imageDataUri(data: Json): string | undefined {
  for (const type of IMAGE_TYPES) {
    const encoded = text(data[type]);
    if (encoded === '' || encoded.length > MAX_RICH_CHARS) continue;
    const compact = encoded.replace(/\s/g, '');
    if (BASE64.test(compact)) return `data:${type};base64,${compact}`;
  }
  return undefined;
}

/** The richest representation that can be shown without running anything. */
function display(data: Json): NotebookOutput | undefined {
  const dataUri = imageDataUri(data);
  if (dataUri !== undefined) return { type: 'image', dataUri };
  const rich = (type: string): string | undefined => {
    const value = text(data[type]);
    return value === '' || value.length > MAX_RICH_CHARS ? undefined : value;
  };
  const svg = rich('image/svg+xml');
  if (svg !== undefined) return { type: 'svg', svg };
  const html = rich('text/html');
  if (html !== undefined) return { type: 'html', html };
  const markdown = rich('text/markdown');
  if (markdown !== undefined) return { type: 'markdown', text: clipped(markdown) };
  const plain = text(data['text/plain']);
  return plain === '' ? undefined : { type: 'text', text: clipped(plain), error: false };
}

/** Terminal colour codes in tracebacks and streams. */
const ANSI = new RegExp(`${String.fromCharCode(27)}\\[[0-9;?]*[A-Za-z]`, 'g');

function output(value: unknown): NotebookOutput | undefined {
  const source = object(value);
  switch (source.output_type) {
    case 'stream':
      return {
        type: 'text',
        text: clipped(text(source.text).replace(ANSI, '')),
        error: source.name === 'stderr',
      };
    case 'error': {
      const trace = Array.isArray(source.traceback)
        ? source.traceback.filter((line) => typeof line === 'string').join('\n')
        : `${text(source.ename)}: ${text(source.evalue)}`;
      return { type: 'text', text: clipped(trace.replace(ANSI, '')), error: true };
    }
    case 'execute_result':
    case 'display_data':
      return display(object(source.data));
    default:
      return undefined;
  }
}

function cell(value: unknown): NotebookCell {
  const source = object(value);
  const type = source.cell_type === 'markdown' || source.cell_type === 'code';
  const attachments = new Map<string, string>();
  for (const [name, data] of Object.entries(object(source.attachments))) {
    const dataUri = imageDataUri(object(data));
    if (dataUri !== undefined) attachments.set(name, dataUri);
  }
  const outputs = Array.isArray(source.outputs) ? source.outputs.slice(0, MAX_OUTPUTS) : [];
  return {
    type: type ? (source.cell_type as 'markdown' | 'code') : 'raw',
    source: clipped(text(source.source)),
    ...(typeof source.execution_count === 'number'
      ? { executionCount: source.execution_count }
      : {}),
    attachments,
    outputs: outputs.map(output).filter((item) => item !== undefined),
  };
}

/** `undefined` when `json` is not an nbformat 4 notebook. */
export function parseNotebook(json: string): NotebookData | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return undefined;
  }
  const notebook = object(parsed);
  if (!Array.isArray(notebook.cells)) return undefined;
  const metadata = object(notebook.metadata);
  const extension = text(object(metadata.language_info).file_extension).replace(/^\./, '');
  return {
    extension: extension === '' ? 'py' : extension,
    cells: notebook.cells.slice(0, MAX_CELLS).map(cell),
    truncated: notebook.cells.length > MAX_CELLS,
  };
}
