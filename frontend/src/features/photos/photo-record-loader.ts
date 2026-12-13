import m from 'mithril';
import type { PhotosClient } from '../../api/client/photos-client';
import type { Location, PhotoRecord } from '../../models';
import { WeightedLru } from '../../utilities/weighted-lru';

const CACHE_ENTRIES = 512;

/**
 * Lazily reads photo captions and tags for the picture tooltip. The first request for a photo
 * returns nothing and fetches in the background; the result is cached per photo, and a failed read
 * is cached as "none" so it is not retried on every render.
 */
export class PhotoRecordLoader {
  private readonly cache = new WeightedLru<PhotoRecord | undefined>(CACHE_ENTRIES, () => 1);
  private readonly pending = new Set<string>();

  constructor(
    private readonly client: Pick<PhotosClient, 'getPhotoRecord'>,
    private readonly redraw: () => void = m.redraw,
  ) {}

  /** The cached record for `location`, or undefined while it is read (or when there is none). */
  recordFor(location: Location): PhotoRecord | undefined {
    const key = location.uri;
    if (this.cache.has(key)) return this.cache.get(key);
    if (this.pending.has(key)) return undefined;
    this.pending.add(key);
    this.client
      .getPhotoRecord(location)
      .then((record) => {
        this.cache.set(key, record);
      })
      .catch(() => {
        this.cache.set(key, undefined);
      })
      .finally(() => {
        this.pending.delete(key);
        this.redraw();
      });
    return undefined;
  }
}
