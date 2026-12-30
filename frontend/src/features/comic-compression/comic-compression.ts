import type {
  ComicCompression,
  ComicCopyNaming,
  ComicFormat,
  ComicLandscape,
  ComicOutput,
  ComicResizeMode,
  EntrySummary,
} from '../../models';

/** Opens "Compress comics…" for the selected CBR/CBZ files and folders (task 0562). */
export const COMPRESS_COMICS_ACTION_ID = 'client.compressComics';

const COMIC_EXTENSIONS: ReadonlySet<string> = new Set(['cbz', 'cbr']);

/** A folder may hold comics, so it is offered too; the backend picks the CBR and CBZ files in it. */
export function isComicEntry(entry: EntrySummary): boolean {
  if (entry.kind === 'directory') return true;
  const extension = (entry.extension ?? entry.name.split('.').pop() ?? '').toLowerCase();
  return entry.kind === 'file' && COMIC_EXTENSIONS.has(extension);
}

/** The dialog's text fields stay strings until they are checked. */
export interface ComicCompressionForm {
  quality: string;
  targetHeight: string;
  maxDimension: string;
  resizeMode: ComicResizeMode;
  format: ComicFormat;
  landscape: ComicLandscape;
  skipCompression: boolean;
  minSavings: string;
  output: ComicOutput;
  copyNaming: ComicCopyNaming;
}

export function defaultComicForm(): ComicCompressionForm {
  return {
    quality: '80',
    targetHeight: '1800',
    maxDimension: '1200',
    resizeMode: 'height',
    format: 'webp',
    landscape: 'keep',
    skipCompression: false,
    minSavings: '5',
    output: 'copy',
    copyNaming: 'optimized',
  };
}

function whole(text: string, min: number, max: number): number | undefined {
  const value = Number(text.trim());
  return text.trim() !== '' && Number.isInteger(value) && value >= min && value <= max
    ? value
    : undefined;
}

/** The request for the form, or `undefined` when a number is missing or out of range. */
export function buildComicCompression(form: ComicCompressionForm): ComicCompression | undefined {
  const quality = whole(form.quality, 1, 100);
  const targetHeight = whole(form.targetHeight, 1, Number.MAX_SAFE_INTEGER);
  const maxDimension = whole(form.maxDimension, 1, Number.MAX_SAFE_INTEGER);
  const minSavings = Number(form.minSavings.trim());
  if (
    quality === undefined ||
    targetHeight === undefined ||
    maxDimension === undefined ||
    form.minSavings.trim() === '' ||
    !Number.isFinite(minSavings) ||
    minSavings < 0 ||
    minSavings > 100
  ) {
    return undefined;
  }
  return {
    quality,
    targetHeight,
    maxDimension,
    resizeMode: form.resizeMode,
    format: form.format,
    landscape: form.landscape,
    skipCompression: form.skipCompression,
    minSavings,
    output: form.output,
    copyNaming: form.copyNaming,
  };
}
