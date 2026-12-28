import type { Location } from './location';

/** Pick state of a photo; `reject` is stored as `xmp:Rating` -1 (task 0518). */
export type PhotoFlag = 'none' | 'pick' | 'reject';

/** Colour label, stored as `xmp:Label`. */
export type PhotoColorLabel = 'none' | 'red' | 'yellow' | 'green' | 'blue';

/** What a `cullPhotos` operation changes; an absent field is left alone. */
export interface PhotoCullingChange {
  /** Stars, 0 to 5. */
  readonly rating?: number;
  readonly flag?: PhotoFlag;
  readonly label?: PhotoColorLabel;
}

/** The culling values stored for one photo. */
export interface PhotoCulling {
  readonly location: Location;
  /** Stars, 0 (unrated) to 5. */
  readonly rating: number;
  readonly flag: PhotoFlag;
  readonly label: PhotoColorLabel;
  /** The photo or its sidecar could not be read. */
  readonly unreadable?: boolean;
}
