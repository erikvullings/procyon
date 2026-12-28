import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary } from '../../models';
import {
  bytesToDataUri,
  type ImageRangeClient,
  previewExtension,
  readFullImageDataUri,
} from './content-preview';
import type { ImageDecodeSupport } from './image-decode-support';

/** Client surface needed to show a picture, whoever decodes it. */
export type ViewerImageClient = ImageRangeClient & Pick<WorkspaceClient, 'getImageRendition'>;

/** RAW and Photoshop files, which no web view decodes. */
const ALWAYS_RENDERED = [
  'dng',
  'cr2',
  'cr3',
  'nef',
  'nrw',
  'arw',
  'sr2',
  'pef',
  'orf',
  'raf',
  'psd',
  'psb',
];
const HEIC_EXTENSIONS = ['heic', 'heif', 'hif'];
const TIFF_EXTENSIONS = ['tif', 'tiff'];

/** Pictures the viewer shows although not every web view can decode them. */
export const RENDITION_IMAGE_EXTENSIONS: readonly string[] = [
  ...HEIC_EXTENSIONS,
  ...TIFF_EXTENSIONS,
  ...ALWAYS_RENDERED,
];

/** Whether the backend has to draw `entry` for this web view. */
export function needsRendition(entry: EntrySummary, support: ImageDecodeSupport): boolean {
  const extension = previewExtension(entry);
  if (extension === undefined) return false;
  if (extension === 'avif') return !support.avif;
  if (HEIC_EXTENSIONS.includes(extension)) return !support.heic;
  if (TIFF_EXTENSIONS.includes(extension)) return !support.tiff;
  return ALWAYS_RENDERED.includes(extension);
}

const SMALLEST_SCREEN_EDGE = 1024;
const LARGEST_SCREEN_EDGE = 4096;
const UNKNOWN_SCREEN_EDGE = 2048;

/** The longest edge, in device pixels, that fills this screen. */
export function screenRenditionEdge(): number {
  const edge = Math.ceil(
    Math.max(window.screen?.width ?? 0, window.screen?.height ?? 0) *
      (window.devicePixelRatio || 1),
  );
  if (edge <= 0) return UNKNOWN_SCREEN_EDGE;
  return Math.min(LARGEST_SCREEN_EDGE, Math.max(SMALLEST_SCREEN_EDGE, edge));
}

function renditionMimeType(bytes: Uint8Array): string {
  if (bytes[0] === 0x89) return 'image/png';
  return bytes[0] === 0x52 ? 'image/webp' : 'image/jpeg';
}

/** The backend's copy of a picture, at most `maxPx` long or in full size, as a `data:` URI. */
export async function readRenditionDataUri(
  client: Pick<WorkspaceClient, 'getImageRendition'>,
  entry: EntrySummary,
  maxPx: number | undefined,
  signal: AbortSignal,
): Promise<string> {
  const bytes = await client.getImageRendition(
    entry.location,
    { format: 'jpeg', ...(maxPx === undefined ? {} : { maxPx }) },
    signal,
  );
  return bytesToDataUri(bytes, renditionMimeType(bytes));
}

/** A picture for the screen: the file itself, or a screen-sized rendition of it. */
export async function readViewerImageDataUri(
  client: ViewerImageClient,
  entry: EntrySummary,
  support: ImageDecodeSupport,
  signal: AbortSignal,
): Promise<string> {
  if (!needsRendition(entry, support)) return readFullImageDataUri(client, entry, signal);
  try {
    return await readRenditionDataUri(client, entry, screenRenditionEdge(), signal);
  } catch (error: unknown) {
    // Most web views do show AVIF: where only the backend cannot, the file itself is tried.
    if (signal.aborted || previewExtension(entry) !== 'avif') throw error;
    return readFullImageDataUri(client, entry, signal);
  }
}
