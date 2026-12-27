import m from 'mithril';

import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary } from '../../models';
import { thumbnailMimeType } from '../../utilities/image-mime';
import { WeightedLru } from '../../utilities/weighted-lru';
import { isParentEntry } from '../panes/parent-entry';

export type ThumbnailSize = 'small' | 'medium' | 'large';

type ThumbnailClient = Pick<WorkspaceClient, 'getThumbnail' | 'readFileRange'>;

/** Video containers beyond the bundled H.264/MP4 decoder; only a platform generator draws them
 * (task 0501), and the backend answers 404 where there is none. */
const PLATFORM_VIDEO_EXTENSIONS = ['mkv', 'webm', 'avi', 'wmv', 'mpg', 'mpeg', '3gp', 'flv'];
/** Documents only a platform generator draws (task 0501). */
const OFFICE_EXTENSIONS = [
  'doc',
  'docx',
  'xls',
  'xlsx',
  'ppt',
  'pptx',
  'odt',
  'ods',
  'odp',
  'rtf',
  'pages',
  'numbers',
  'key',
];
/** Still pictures whose thumbnail may need the whole file, so list rows only ask for tiny ones:
 * plain images, PDF, TIFF-based and Fuji/Canon RAW, HEIF and Photoshop (tasks 0500, 0501). */
const PICTURE_EXTENSIONS = [
  'jpg',
  'jpeg',
  'png',
  'gif',
  'webp',
  'bmp',
  'pdf',
  'tif',
  'tiff',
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
  'heic',
  'heif',
  'hif',
  'avif',
  'psd',
  'psb',
];

/** Extensions the backend can generate a preview for (tasks 0134, 0501). Kept in sync with the
 * `SUPPORTED_*_EXTENSIONS` lists of `fm_metadata`, the platform-only list in `fm_application`'s
 * thumbnail module and the cbz/cbr special case. A small `svg` is the exception: the browser
 * draws its markup itself. */
const THUMBNAILABLE_EXTENSIONS = new Set([
  ...PICTURE_EXTENSIONS,
  ...PLATFORM_VIDEO_EXTENSIONS,
  ...OFFICE_EXTENSIONS,
  'ico',
  'cbz',
  'cbr',
  'mp4',
  'm4v',
  'mov',
  'svg',
]);

/** Audio formats whose embedded cover picture the backend can extract (task 0346). Kept in sync
 * with `fm_metadata::SUPPORTED_AUDIO_EXTENSIONS`. Only requested for grid tiles: reading tags off
 * every audio row of a long list would cost far more than a 16px icon is worth. */
const AUDIO_THUMBNAIL_EXTENSIONS = new Set([
  'mp3',
  'flac',
  'm4a',
  'aac',
  'ogg',
  'oga',
  'opus',
  'wav',
  'wma',
  'ape',
  'wv',
  'aiff',
  'aif',
]);

/** Large images are not useful as 16px list-row previews, but grid tiles must request them:
 * opening a cloud-backed placeholder is what lets OneDrive produce the visible thumbnail. */
const LIST_THUMBNAIL_SIZE_LIMIT_BYTES = 3 * 1024;
/** An SVG this small (tabler-style icons are 1-2 KB) is inlined as it is. A larger one is drawn by
 * the backend for grid tiles, up to its own source limit, so its markup is never held here. */
const INLINE_SVG_SIZE_LIMIT_BYTES = 4 * 1024;
/** Matches `fm_metadata::MAX_SVG_BYTES`. */
const DRAWN_SVG_SIZE_LIMIT_BYTES = 2 * 1024 * 1024;

const SIZE_GATED_EXTENSIONS = new Set([...PICTURE_EXTENSIONS, ...OFFICE_EXTENSIONS]);

function exceedsThumbnailSizeLimit(entry: EntrySummary, size: ThumbnailSize): boolean {
  if (isSvg(entry)) {
    if (isInlineSvg(entry)) return false;
    return size === 'small' || (entry.size ?? 0) > DRAWN_SVG_SIZE_LIMIT_BYTES;
  }
  if (size !== 'small') return false;
  const extension = (entry.extension ?? '').toLocaleLowerCase();
  if (!SIZE_GATED_EXTENSIONS.has(extension)) return false;
  return entry.size !== undefined && entry.size > LIST_THUMBNAIL_SIZE_LIMIT_BYTES;
}

function isThumbnailable(entry: EntrySummary, size: ThumbnailSize): boolean {
  if (isParentEntry(entry.id)) return false;
  // A folder's thumbnail is the cover art found inside it (task 0346). The backend answers 404
  // for folders without any, so callers only ask for tiles whose folder style is switched on.
  if (entry.kind === 'directory') return size !== 'small';
  if (entry.kind !== 'file') return false;
  if (AUDIO_THUMBNAIL_EXTENSIONS.has((entry.extension ?? '').toLocaleLowerCase())) {
    return size !== 'small';
  }
  if (!THUMBNAILABLE_EXTENSIONS.has((entry.extension ?? '').toLocaleLowerCase())) return false;
  return !exceedsThumbnailSizeLimit(entry, size);
}

function isSvg(entry: EntrySummary): boolean {
  return (entry.extension ?? '').toLocaleLowerCase() === 'svg';
}

function isInlineSvg(entry: EntrySummary): boolean {
  return isSvg(entry) && (entry.size === undefined || entry.size <= INLINE_SVG_SIZE_LIMIT_BYTES);
}

function cacheKey(entry: EntrySummary, size: ThumbnailSize): string {
  // An inlined SVG's rendering doesn't depend on the requested tile size (the browser scales the vector
  // markup itself), so it's fetched and cached once per file rather than once per size.
  return isInlineSvg(entry) ? entry.location.uri : `${entry.location.uri}:${size}`;
}

function bytesToDataUri(bytes: Uint8Array, mimeType: string): string {
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return `data:${mimeType};base64,${btoa(binary)}`;
}

/** Lazily resolves and caches thumbnails without delaying directory row/tile
 * rendering (task 0134) - mirrors {@link NativeIconLoader}'s lazy/dedup/cache
 * shape, keyed per entry+size rather than per extension since a thumbnail is
 * specific to one file's content, not shared across every file of a type. */
/** Caps how many thumbnail/`readFileRange` requests are in flight at once. A directory full of
 * many thumbnailable files (e.g. a folder of SVGs) previously fired one request per visible tile
 * in the same render pass, with only same-key dedup - flooding the server and tripping its rate
 * limiter (429 Too Many Requests) well before any of them completed. */
const MAX_CONCURRENT_REQUESTS = 4;

interface PendingThumbnail {
  readonly key: string;
  readonly entry: EntrySummary;
  readonly size: ThumbnailSize;
  readonly controller: AbortController;
  readonly subscribers: Set<symbol>;
  state: 'queued' | 'active';
}

const UNSCOPED_SUBSCRIBER = Symbol('unscoped-thumbnail-request');

/** Characters of data URI kept across the small list-row thumbnails and SVG icons (about 24 MB of
 * string data); older ones are re-requested on demand, and the backend serves those from its own
 * thumbnail cache. */
const LIST_THUMBNAIL_CACHE_BUDGET_CHARS = 24_000_000;

/** Grid tiles (medium and large) are far bigger than a row icon, so they are kept only briefly:
 * a tile that has not been drawn for this long is dropped, and the total is capped as well. A
 * thumbnail that is still on screen is drawn on every render, which keeps it alive. */
const GRID_THUMBNAIL_TTL_MS = 60_000;
const GRID_THUMBNAIL_CACHE_BUDGET_CHARS = 12_000_000;
/** How often idle grid thumbnails are actually freed, while there are any. */
const GRID_THUMBNAIL_SWEEP_MS = 15_000;

export class ThumbnailLoader {
  private readonly thumbnails = new WeightedLru<string | undefined>(
    LIST_THUMBNAIL_CACHE_BUDGET_CHARS,
    (uri) => uri?.length ?? 64,
  );
  private readonly gridThumbnails: WeightedLru<string | undefined>;
  private sweepTimer: ReturnType<typeof setInterval> | undefined;
  private readonly pending = new Map<string, PendingThumbnail>();
  private activeRequestCount = 0;
  private readonly waiting: PendingThumbnail[] = [];

  constructor(
    private readonly client: ThumbnailClient,
    private readonly redraw: () => void = m.redraw,
    now: () => number = () => Date.now(),
  ) {
    this.gridThumbnails = new WeightedLru<string | undefined>(
      GRID_THUMBNAIL_CACHE_BUDGET_CHARS,
      (uri) => uri?.length ?? 64,
      { maxAgeMs: GRID_THUMBNAIL_TTL_MS, now },
    );
  }

  /** Grid-size rasters are the big ones; list-row thumbnails and SVG icons are tiny. */
  private cacheFor(entry: EntrySummary, size: ThumbnailSize): WeightedLru<string | undefined> {
    return size === 'small' || isInlineSvg(entry) ? this.thumbnails : this.gridThumbnails;
  }

  /** Frees idle grid thumbnails on a timer, since nothing else touches them once the grid is gone;
   * the timer stops itself when the cache is empty. */
  private scheduleGridSweep(): void {
    if (this.sweepTimer !== undefined) return;
    this.sweepTimer = setInterval(() => {
      this.gridThumbnails.prune();
      if (this.gridThumbnails.size === 0 && this.sweepTimer !== undefined) {
        clearInterval(this.sweepTimer);
        this.sweepTimer = undefined;
      }
    }, GRID_THUMBNAIL_SWEEP_MS);
  }

  thumbnailDataUri(entry: EntrySummary, size: ThumbnailSize): string | undefined {
    return this.thumbnailDataUriFor(entry, size, UNSCOPED_SUBSCRIBER);
  }

  /** Cache size for memory diagnostics: entries held and the characters of their data URIs. */
  stats(): { readonly count: number; readonly chars: number } {
    let chars = 0;
    for (const cache of [this.thumbnails, this.gridThumbnails]) {
      for (const uri of cache.values()) chars += uri?.length ?? 0;
    }
    return { count: this.thumbnails.size + this.gridThumbnails.size, chars };
  }

  createViewport(): ThumbnailViewport {
    return new ThumbnailViewport(this);
  }

  thumbnailDataUriFor(
    entry: EntrySummary,
    size: ThumbnailSize,
    subscriber: symbol,
  ): string | undefined {
    if (!isThumbnailable(entry, size)) return undefined;
    const key = cacheKey(entry, size);
    const cache = this.cacheFor(entry, size);
    if (cache.has(key)) return cache.get(key);
    const existing = this.pending.get(key);
    if (existing !== undefined && !existing.controller.signal.aborted) {
      existing.subscribers.add(subscriber);
      return undefined;
    }

    const request: PendingThumbnail = {
      key,
      entry,
      size,
      controller: new AbortController(),
      subscribers: new Set([subscriber]),
      state: this.activeRequestCount < MAX_CONCURRENT_REQUESTS ? 'active' : 'queued',
    };
    this.pending.set(key, request);
    if (request.state === 'active') {
      this.startRequest(request);
    } else {
      this.waiting.push(request);
    }
    return undefined;
  }

  unsubscribe(key: string, subscriber: symbol): void {
    const request = this.pending.get(key);
    if (request === undefined) return;
    request.subscribers.delete(subscriber);
    if (request.subscribers.size > 0) return;

    request.controller.abort();
    if (request.state === 'queued') {
      this.pending.delete(key);
    }
  }

  private startRequest(request: PendingThumbnail): void {
    this.activeRequestCount += 1;
    const signal = request.controller.signal;
    const result = isInlineSvg(request.entry)
      ? this.readSvgDataUri(request.entry, signal)
      : this.client
          .getThumbnail(request.entry.location.uri, request.size, signal)
          .then((bytes) =>
            bytes === undefined ? undefined : bytesToDataUri(bytes, thumbnailMimeType(bytes)),
          );
    void result
      .then((dataUri) => {
        if (!signal.aborted) this.storeResult(request, dataUri);
      })
      .catch(() => {
        if (!signal.aborted) this.storeResult(request, undefined);
      })
      .finally(() => {
        this.activeRequestCount -= 1;
        if (this.pending.get(request.key) === request) this.pending.delete(request.key);
        this.startWaitingRequests();
        this.redraw();
      });
  }

  private storeResult(request: PendingThumbnail, dataUri: string | undefined): void {
    const cache = this.cacheFor(request.entry, request.size);
    cache.set(request.key, dataUri);
    if (cache === this.gridThumbnails) this.scheduleGridSweep();
  }

  private startWaitingRequests(): void {
    while (this.activeRequestCount < MAX_CONCURRENT_REQUESTS) {
      const request = this.waiting.shift();
      if (request === undefined) return;
      if (request.controller.signal.aborted || this.pending.get(request.key) !== request) continue;
      request.state = 'active';
      this.startRequest(request);
    }
  }

  /** Small SVGs render natively in the browser, so this reads the raw markup directly rather
   * than asking the backend to rasterize them. */
  private async readSvgDataUri(
    entry: EntrySummary,
    signal: AbortSignal,
  ): Promise<string | undefined> {
    const chunk = await this.client.readFileRange(
      {
        location: entry.location,
        offset: 0,
        length: INLINE_SVG_SIZE_LIMIT_BYTES,
      },
      signal,
    );
    if (!chunk.eof) return undefined;
    return bytesToDataUri(Uint8Array.from(chunk.data), 'image/svg+xml');
  }
}

/** Tracks one grid's rendered tiles so requests that scroll out of its viewport can be cancelled. */
export class ThumbnailViewport {
  private readonly subscriber = Symbol('thumbnail-viewport');
  private previousKeys = new Set<string>();
  private currentKeys = new Set<string>();

  constructor(private readonly loader: ThumbnailLoader) {}

  beginFrame(): void {
    this.currentKeys.clear();
  }

  thumbnailDataUri(entry: EntrySummary, size: ThumbnailSize): string | undefined {
    if (isThumbnailable(entry, size)) this.currentKeys.add(cacheKey(entry, size));
    return this.loader.thumbnailDataUriFor(entry, size, this.subscriber);
  }

  endFrame(): void {
    for (const key of this.previousKeys) {
      if (!this.currentKeys.has(key)) this.loader.unsubscribe(key, this.subscriber);
    }
    [this.previousKeys, this.currentKeys] = [this.currentKeys, this.previousKeys];
  }

  dispose(): void {
    for (const key of this.previousKeys) this.loader.unsubscribe(key, this.subscriber);
    for (const key of this.currentKeys) this.loader.unsubscribe(key, this.subscriber);
    this.previousKeys.clear();
    this.currentKeys.clear();
  }
}
