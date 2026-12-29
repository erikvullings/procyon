/** Batch image actions (task 0536); mirrors the `transformImages` request. */
export type ImageTurn = 'clockwise' | 'half' | 'anticlockwise' | 'flipHorizontal' | 'flipVertical';

export type ImageResizeMode = 'longestSide' | 'width' | 'height' | 'percent';

export type ImageOutputFormat = 'jpeg' | 'png' | 'webp' | 'tiff' | 'avif' | 'heic';

export type ImageColorHandling = 'srgb' | 'keep';

export type ImageUnalignedRotation = 'reencode' | 'orientationTag';

export type ImageMetadataPolicy = 'keep' | 'removeLocation' | 'strip';

export type ImageKeptField = 'copyright' | 'author' | 'dateTaken';

export interface ImageTransform {
  readonly turn?: ImageTurn;
  /** Turn the pixels (without loss for JPEG where possible), not only the orientation tag. */
  readonly rotatePixels?: boolean;
  /** For a JPEG that cannot be turned without loss. */
  readonly unaligned?: ImageUnalignedRotation;
  readonly resize?: {
    readonly mode: ImageResizeMode;
    readonly value: number;
    readonly onlyShrink?: boolean;
  };
  readonly format?: ImageOutputFormat;
  /** Absent converts to sRGB when the format changes and keeps the profile otherwise. */
  readonly color?: ImageColorHandling;
  /** JPEG, AVIF and HEIC quality, 1 to 100. */
  readonly quality: number;
  readonly metadata?: ImageMetadataPolicy;
  /** Fields kept by `strip`. */
  readonly keep?: ImageKeptField[];
  /** Added to each name before the extension. */
  readonly suffix?: string;
}

export interface ImagePreset {
  readonly name: string;
  readonly transform: ImageTransform;
}
