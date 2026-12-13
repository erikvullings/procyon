import m from 'mithril';

/** Seconds per photo for each speed step, slowest first. The default is a calm pace. */
export const SLIDESHOW_STEPS_MS: readonly number[] = [
  1000, 2000, 3000, 4500, 6000, 9000, 12000, 20000, 30000,
];
const DEFAULT_STEP = 4;

let stepIndex = DEFAULT_STEP;
let timer: ReturnType<typeof setInterval> | undefined;
let advance: (() => boolean) | undefined;

/** Whether the lightbox slideshow is advancing through the folder. */
export function slideshowRunning(): boolean {
  return timer !== undefined;
}

/** The current pace in milliseconds per photo. */
export function slideshowIntervalMs(): number {
  return SLIDESHOW_STEPS_MS[stepIndex] ?? SLIDESHOW_STEPS_MS[DEFAULT_STEP] ?? 6000;
}

/**
 * Starts advancing every pace step. `next` moves to the following photo and returns false at the
 * end of the folder, which stops the slideshow.
 */
export function startSlideshow(next: () => boolean): void {
  advance = next;
  restart();
  m.redraw();
}

/** Stops the slideshow; a no-op when it is not running. */
export function stopSlideshow(): void {
  if (timer !== undefined) clearInterval(timer);
  timer = undefined;
  advance = undefined;
  m.redraw();
}

/** Moves one pace step faster or slower; speed stops at the fastest and slowest steps. */
export function changeSlideshowSpeed(direction: 'faster' | 'slower'): void {
  const delta = direction === 'faster' ? -1 : 1;
  stepIndex = Math.min(SLIDESHOW_STEPS_MS.length - 1, Math.max(0, stepIndex + delta));
  if (timer !== undefined) restart();
  m.redraw();
}

function restart(): void {
  if (timer !== undefined) clearInterval(timer);
  timer = setInterval(() => {
    if (advance?.() === true) return;
    stopSlideshow();
  }, slideshowIntervalMs());
}
