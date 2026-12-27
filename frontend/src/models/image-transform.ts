/** Batch image actions (task 0536); mirrors the `transformImages` request. */
export type ImageTurn = 'clockwise' | 'half' | 'anticlockwise' | 'flipHorizontal' | 'flipVertical';

export type ImageResizeMode = 'longestSide' | 'width' | 'height' | 'percent';

export type ImageOutputFormat = 'jpeg' | 'png' | 'webp' | 'tiff';

export type ImageMetadataPolicy = 'keep' | 'removeLocation' | 'strip';

export type ImageKeptField = 'copyright' | 'author' | 'dateTaken';

export interface ImageTransform {
  readonly turn?: ImageTurn;
  /** Re-encode a rotated picture instead of only recording its orientation. */
  readonly rotatePixels?: boolean;
  readonly resize?: {
    readonly mode: ImageResizeMode;
    readonly value: number;
    readonly onlyShrink?: boolean;
  };
  readonly format?: ImageOutputFormat;
  /** JPEG quality, 1 to 100. */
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
