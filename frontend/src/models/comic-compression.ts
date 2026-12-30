/** How a picture is scaled (task 0562); mirrors the `comicCompression` request. */
export type ComicResizeMode = 'height' | 'width' | 'largest' | 'smallest';
export type ComicFormat = 'webp' | 'png' | 'jpeg';
export type ComicLandscape = 'keep' | 'split' | 'rotate';
/** `copy` writes a new CBR beside each comic; `overwrite` replaces it and keeps the original. */
export type ComicOutput = 'copy' | 'overwrite';
export type ComicCopyNaming = 'optimized' | 'compressed';

/** The settings of a `compressComics` operation (task 0562). */
export interface ComicCompression {
  /** Quality for lossy formats, 1-100. */
  quality: number;
  /** Pictures are scaled to this height when `resizeMode` is `height`. */
  targetHeight: number;
  /** Width or side length for the other resize modes. */
  maxDimension: number;
  resizeMode: ComicResizeMode;
  format: ComicFormat;
  landscape: ComicLandscape;
  /** Repack the archive without touching its pictures. */
  skipCompression: boolean;
  /** Minimum saving in percent for a result to be written, 0-100. */
  minSavings: number;
  output: ComicOutput;
  copyNaming: ComicCopyNaming;
}
