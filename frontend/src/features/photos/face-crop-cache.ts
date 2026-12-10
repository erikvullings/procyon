import type { PhotosClient } from '../../api/client/photos-client';

export type FaceCropClient = Pick<PhotosClient, 'getFaceCrop'>;

const CROP_EDGE = 96;

/**
 * Face crops as object URLs. A URL lives as long as its face is on screen: `retain` revokes every
 * URL whose face is not in the list any more, and `dispose` revokes all of them.
 */
export class FaceCropCache {
  private readonly urls = new Map<string, string>();
  /** Faces being fetched, or fetched without a crop to show: not asked again while shown. */
  private readonly asked = new Set<string>();
  private keep: ReadonlySet<string> | undefined;
  private generation = 0;

  constructor(
    private readonly client: FaceCropClient,
    private readonly onChange: () => void,
  ) {}

  /** The object URL of a crop; undefined while loading or when the host has no crop. */
  urlOf(faceId: string): string | undefined {
    const known = this.urls.get(faceId);
    if (known === undefined && !this.asked.has(faceId)) this.load(faceId);
    return known;
  }

  /** Revokes the crops of faces that are no longer shown. */
  retain(faceIds: Iterable<string>): void {
    const keep = new Set(faceIds);
    this.keep = keep;
    for (const faceId of this.asked) if (!keep.has(faceId)) this.asked.delete(faceId);
    for (const [faceId, url] of this.urls) {
      if (!keep.has(faceId)) {
        URL.revokeObjectURL(url);
        this.urls.delete(faceId);
      }
    }
  }

  dispose(): void {
    this.generation += 1;
    this.retain([]);
    this.asked.clear();
  }

  private load(faceId: string): void {
    const token = this.generation;
    this.asked.add(faceId);
    void this.client
      .getFaceCrop(faceId, CROP_EDGE)
      .then((bytes) => {
        if (token !== this.generation || bytes === undefined) return;
        if (this.keep !== undefined && !this.keep.has(faceId)) return;
        const blob = new Blob([new Uint8Array(bytes)], { type: 'image/jpeg' });
        this.urls.set(faceId, URL.createObjectURL(blob));
        this.onChange();
      })
      .catch(() => undefined);
  }
}
