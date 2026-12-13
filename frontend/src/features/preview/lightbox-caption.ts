import m from 'mithril';

/** Caption size relative to the default; Cmd/Ctrl +/- move it one step at a time. */
export const CAPTION_SCALE_MIN = 0.6;
export const CAPTION_SCALE_MAX = 3;
const CAPTION_SCALE_STEP = 1.15;

let visible = true;
let scale = 1;

/** Whether the lightbox shows the photo's caption under the picture. */
export function captionsVisible(): boolean {
  return visible;
}

/** Relative caption size: 1 is the default, larger in full screen by its viewport-based base. */
export function captionScale(): number {
  return scale;
}

export function toggleCaptions(): void {
  visible = !visible;
  m.redraw();
}

/** Makes the caption one step larger or smaller, within its limits. */
export function changeCaptionScale(direction: 'larger' | 'smaller'): void {
  const factor = direction === 'larger' ? CAPTION_SCALE_STEP : 1 / CAPTION_SCALE_STEP;
  scale = Math.min(CAPTION_SCALE_MAX, Math.max(CAPTION_SCALE_MIN, scale * factor));
  m.redraw();
}
