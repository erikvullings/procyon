/** Caption size range as a percentage of the default; mirrors the backend's limits. */
export const CAPTION_SCALE_MIN_PERCENT = 60;
export const CAPTION_SCALE_MAX_PERCENT = 300;
const CAPTION_SCALE_STEP = 1.15;

/** The caption size one step larger or smaller, within its limits. */
export function nextCaptionScalePercent(percent: number, direction: 'larger' | 'smaller'): number {
  const factor = direction === 'larger' ? CAPTION_SCALE_STEP : 1 / CAPTION_SCALE_STEP;
  const next = Math.round(percent * factor);
  return Math.min(CAPTION_SCALE_MAX_PERCENT, Math.max(CAPTION_SCALE_MIN_PERCENT, next));
}
