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

export function actionsFor(sources: PdfSources): PdfToolsAction[] {
  if (sources.kind === 'picture') return ['imagesToPdf'];
  if (sources.kind === 'none') return [];
  const each: PdfToolsAction[] = ['split', 'extract', 'delete', 'rotate', 'compress'];
  return sources.entries.length > 1 ? ['merge', ...each] : each;
}

/** `arrange` belongs to the viewer's page strip, not to this form. */
export type PdfToolsAction = Exclude<PdfAction, 'arrange'>;

export interface PdfForm {
  readonly action: PdfToolsAction;
  readonly nameTemplate: string;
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
  nameTemplate: '',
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

/** `name` with `.pdf` on the end; empty stays empty, and `undefined` when it is not a file name. */
export function pdfFileName(name: string): string | undefined {
  const trimmed = name.trim();
  if (INVALID_NAME.test(trimmed) || trimmed === '.' || trimmed === '..') return undefined;
  return trimmed === '' || /\.pdf$/i.test(trimmed) ? trimmed : `${trimmed}.pdf`;
}

/**
 * Whether `template` gives every part of a split its own file name; empty uses the default.
 * Several files also need `{name}`, or one file's parts would take the next one's names.
 */
export function isPartNameTemplate(template: string, files = 1): boolean {
  if (template === '') return true;
  if (files > 1 && !template.includes('{name}')) return false;
  const filled = template.replaceAll('{name}', 'x').replaceAll('{n}', '1');
  return template.includes('{n}') && !/[{}]/.test(filled) && pdfFileName(filled) !== undefined;
}

/** The request the form describes, or `undefined` while it is incomplete. */
export function pdfEditOf(form: PdfForm, files = 1): PdfEdit | undefined {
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
      const full = pdfFileName(form.name);
      if (full === undefined) return undefined;
      return {
        action,
        ...(full === '' ? {} : { name: full }),
        ...(action === 'imagesToPdf' ? { pageSize: form.pageSize } : {}),
        ...secret,
      };
    }
    case 'split': {
      const template = form.nameTemplate.trim();
      if (!isPartNameTemplate(template, files)) return undefined;
      const named = template === '' ? {} : { nameTemplate: template };
      if (form.splitBy === 'ranges') {
        return validPages ? { action, pages, ...named, ...secret } : undefined;
      }
      const every = Number(form.every);
      return Number.isInteger(every) && every > 0
        ? { action, every, ...named, ...secret }
        : undefined;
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
