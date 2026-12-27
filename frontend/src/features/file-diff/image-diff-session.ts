/** The two images of a visual comparison: their bytes as URLs, dimensions and EXIF. */
import { formatBytes } from '../../i18n/format';
import { readImageExif } from '../preview/file-metadata';
import type { RangeClient } from './byte-source';
import type { NamedLocation } from './edit-session';
import type { Side } from './line-diff';

/** Larger pictures are compared as bytes only. */
export const MAX_IMAGE_BYTES = 64 * 1024 * 1024;
const CHUNK_BYTES = 1024 * 1024;

const MEDIA_TYPES: Readonly<Record<string, string>> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  bmp: 'image/bmp',
  avif: 'image/avif',
  svg: 'image/svg+xml',
  ico: 'image/x-icon',
};

export function imageMediaType(name: string): string | undefined {
  return MEDIA_TYPES[name.slice(name.lastIndexOf('.') + 1).toLowerCase()];
}

export interface Dimensions {
  readonly width: number;
  readonly height: number;
}

export type ImageSide =
  | { readonly status: 'loading' }
  | { readonly status: 'failed' }
  | {
      readonly status: 'ready';
      readonly url: string;
      readonly bytes: number;
      readonly exif: Readonly<Record<string, string>>;
      readonly dimensions?: Dimensions;
    };

export interface ImageDiffSession {
  side(side: Side): ImageSide;
  setDimensions(side: Side, dimensions: Dimensions): void;
  dispose(): void;
}

/** One line of the list of what differs besides the picture. */
export interface ImageFact {
  readonly key: 'size' | 'dimensions' | string;
  readonly left: string;
  readonly right: string;
}

export function imageDifferences(left: ImageSide, right: ImageSide): readonly ImageFact[] {
  if (left.status !== 'ready' || right.status !== 'ready') return [];
  const facts = (side: Extract<ImageSide, { status: 'ready' }>): Record<string, string> => ({
    size: formatBytes(side.bytes),
    ...(side.dimensions === undefined
      ? {}
      : { dimensions: `${side.dimensions.width} × ${side.dimensions.height}` }),
    ...side.exif,
  });
  const a = facts(left);
  const b = facts(right);
  return [...new Set([...Object.keys(a), ...Object.keys(b)])]
    .filter((key) => a[key] !== b[key])
    .map((key) => ({ key, left: a[key] ?? '—', right: b[key] ?? '—' }));
}

async function readAll(
  client: RangeClient,
  file: NamedLocation,
  signal: AbortSignal,
): Promise<Uint8Array<ArrayBuffer>> {
  const chunks: ArrayLike<number>[] = [];
  let length = 0;
  for (;;) {
    const chunk = await client.readFileRange(
      { location: file.location, offset: length, length: CHUNK_BYTES },
      signal,
    );
    chunks.push(chunk.data);
    length += chunk.data.length;
    if (chunk.eof || chunk.data.length === 0) break;
    if (length > MAX_IMAGE_BYTES) throw new Error('image too large');
  }
  const bytes = new Uint8Array(length);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  return bytes;
}

export function createImageDiffSession(
  client: RangeClient,
  request: { readonly left: NamedLocation; readonly right: NamedLocation },
  redraw: () => void,
): ImageDiffSession {
  const abort = new AbortController();
  const sides: Record<Side, ImageSide> = {
    left: { status: 'loading' },
    right: { status: 'loading' },
  };

  async function load(side: Side): Promise<void> {
    const file = request[side];
    try {
      const bytes = await readAll(client, file, abort.signal);
      const exif = await readImageExif(bytes);
      if (abort.signal.aborted) return;
      // An SVG shown through <img> runs no script and loads nothing else.
      const url = URL.createObjectURL(
        new Blob([bytes], { type: imageMediaType(file.name) ?? 'application/octet-stream' }),
      );
      sides[side] = {
        status: 'ready',
        url,
        bytes: bytes.length,
        exif: Object.fromEntries(
          Object.entries(exif)
            .filter(([, value]) => value !== undefined)
            .map(([key, value]) => [key, String(value)]),
        ),
      };
    } catch {
      if (abort.signal.aborted) return;
      sides[side] = { status: 'failed' };
    }
    redraw();
  }

  void load('left');
  void load('right');

  return {
    side: (side) => sides[side],
    setDimensions: (side, dimensions) => {
      const current = sides[side];
      if (current.status === 'ready') sides[side] = { ...current, dimensions };
    },
    dispose: () => {
      abort.abort();
      for (const side of Object.values(sides)) {
        if (side.status === 'ready') URL.revokeObjectURL(side.url);
      }
    },
  };
}
