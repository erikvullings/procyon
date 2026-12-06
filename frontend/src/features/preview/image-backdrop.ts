/** Edge of the square the image is shrunk to before its pixels are sampled. */
const SAMPLE_SIZE = 48;
/** Alpha below this counts as transparent; at or above, as visible. */
const TRANSPARENT_BELOW = 32;
/** The image must be at least this share transparent to need a backdrop at all. */
const MIN_TRANSPARENT_SHARE = 0.2;
/** Average luminance (0-255) of the visible pixels below which the image reads as "dark". */
const DARK_LUMINANCE = 80;

/**
 * Whether RGBA pixels describe a transparent image whose visible parts are dark, so it would vanish
 * on the lightbox's black background (typically a black SVG or PNG logo). Opaque dark photos are
 * not flagged: the backdrop is invisible behind them anyway.
 */
export function needsLightBackdrop(rgba: Uint8ClampedArray): boolean {
  let transparent = 0;
  let visible = 0;
  let luminance = 0;
  for (let index = 0; index + 3 < rgba.length; index += 4) {
    const alpha = rgba[index + 3] ?? 0;
    if (alpha < TRANSPARENT_BELOW) {
      transparent += 1;
      continue;
    }
    visible += 1;
    luminance +=
      0.2126 * (rgba[index] ?? 0) +
      0.7152 * (rgba[index + 1] ?? 0) +
      0.0722 * (rgba[index + 2] ?? 0);
  }
  const total = transparent + visible;
  if (total === 0 || visible === 0) return false;
  return transparent / total >= MIN_TRANSPARENT_SHARE && luminance / visible < DARK_LUMINANCE;
}

/** Samples a loaded `<img>` through a tiny canvas; false when it cannot be read. */
export function imageNeedsLightBackdrop(image: HTMLImageElement): boolean {
  try {
    const canvas = document.createElement('canvas');
    canvas.width = SAMPLE_SIZE;
    canvas.height = SAMPLE_SIZE;
    const context = canvas.getContext('2d', { willReadFrequently: true });
    if (context === null) return false;
    context.drawImage(image, 0, 0, SAMPLE_SIZE, SAMPLE_SIZE);
    return needsLightBackdrop(context.getImageData(0, 0, SAMPLE_SIZE, SAMPLE_SIZE).data);
  } catch {
    return false;
  }
}
