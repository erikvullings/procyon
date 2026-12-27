import type { EntrySummary, PdfAction, PdfCompression, PdfEdit, PdfPageSize } from '../../models';

/** Opens "PDF tools…" for the selected PDFs or pictures (task 0537). */
export const PDF_TOOLS_ACTION_ID = 'client.pdfTools';

const PICTURES: ReadonlySet<string> = new Set([
  'jpg',
  'jpeg',
  'png',
  'webp',
  'tif',
  'tiff',
  'bmp',
  'gif',
]);

export interface PdfSources {
  readonly kind: 'pdf' | 'picture' | 'none';
  readonly entries: readonly EntrySummary[];
}

function extensionOf(entry: EntrySummary): string {
  return (entry.extension ?? entry.name.split('.').pop() ?? '').toLowerCase();
}

/** The selection as one kind of input; a mixed selection is neither. */
export function pdfSources(entries: readonly EntrySummary[]): PdfSources {
  const all = (accepts: (extension: string) => boolean): boolean =>
    entries.length > 0 &&
    entries.every((entry) => entry.kind === 'file' && accepts(extensionOf(entry)));
  if (all((extension) => extension === 'pdf')) return { kind: 'pdf', entries };
  if (all((extension) => PICTURES.has(extension))) return { kind: 'picture', entries };
  return { kind: 'none', entries: [] };
}

export function actionsFor(sources: PdfSources): PdfAction[] {
  if (sources.kind === 'picture') return ['imagesToPdf'];
  if (sources.kind === 'none') return [];
  const each: PdfAction[] = ['split', 'extract', 'delete', 'rotate', 'compress'];
  return sources.entries.length > 1 ? ['merge', ...each] : each;
}

export interface PdfForm {
  readonly action: PdfAction;
  readonly splitBy: 'size' | 'ranges';
  readonly every: string;
  readonly pages: string;
  readonly degrees: number;
  readonly pageSize: PdfPageSize;
  readonly compression: PdfCompression;
  readonly password: string;
  readonly removeProtection: boolean;
  readonly name: string;
}

export const DEFAULT_PDF_FORM: PdfForm = {
  action: 'split',
  splitBy: 'size',
  every: '1',
  pages: '',
  degrees: 90,
  pageSize: 'a4',
  compression: 'email',
  password: '',
  removeProtection: false,
  name: '',
};

const RANGES = /^\s*\d+(\s*-\s*\d*)?(\s*,\s*\d+(\s*-\s*\d*)?)*\s*$/;
const INVALID_NAME = /[/\\:*?"<>|\p{Cc}]/u;

/** The request the form describes, or `undefined` while it is incomplete. */
export function pdfEditOf(form: PdfForm): PdfEdit | undefined {
  const { action } = form;
  const secret =
    action === 'imagesToPdf' || form.password === ''
      ? {}
      : {
          password: form.password,
          ...(form.removeProtection ? { removeProtection: true } : {}),
        };
  const pages = form.pages.trim();
  const validPages = RANGES.test(pages);
  switch (action) {
    case 'merge':
    case 'imagesToPdf': {
      const name = form.name.trim();
      if (INVALID_NAME.test(name)) return undefined;
      const full = name === '' || /\.pdf$/i.test(name) ? name : `${name}.pdf`;
      return {
        action,
        ...(full === '' ? {} : { name: full }),
        ...(action === 'imagesToPdf' ? { pageSize: form.pageSize } : {}),
        ...secret,
      };
    }
    case 'split': {
      if (form.splitBy === 'ranges') {
        return validPages ? { action, pages, ...secret } : undefined;
      }
      const every = Number(form.every);
      return Number.isInteger(every) && every > 0 ? { action, every, ...secret } : undefined;
    }
    case 'extract':
    case 'delete':
      return validPages ? { action, pages, ...secret } : undefined;
    case 'rotate':
      if (pages !== '' && !validPages) return undefined;
      return { action, degrees: form.degrees, ...(pages === '' ? {} : { pages }), ...secret };
    case 'compress':
      return { action, compression: form.compression, ...secret };
  }
}

/** The list with the item at `index` moved one place towards the start. */
export function moveUp<T>(items: readonly T[], index: number): T[] {
  const next = [...items];
  const item = next[index];
  const before = next[index - 1];
  if (item === undefined || before === undefined) return next;
  next[index - 1] = item;
  next[index] = before;
  return next;
}
