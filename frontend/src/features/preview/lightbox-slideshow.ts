import m from 'mithril';

/** Milliseconds per photo for each pace step, fastest first. */
export const SLIDESHOW_STEPS_MS: readonly number[] = [
  1000, 2000, 3000, 4500, 6000, 9000, 12000, 20000, 30000,
];

let timer: ReturnType<typeof setInterval> | undefined;
let advance: (() => boolean) | undefined;
let intervalMs = 4500;

/** Whether the lightbox slideshow is advancing through the folder. */
export function slideshowRunning(): boolean {
  return timer !== undefined;
}

/**
 * Starts advancing every `intervalMs`. `next` moves to the following photo and returns false at the
 * end of the folder, which stops the slideshow.
 */
export function startSlideshow(next: () => boolean, pace: number): void {
  advance = next;
  intervalMs = pace;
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

/** Changes the pace of a running slideshow; it takes effect at once. */
export function setSlideshowPace(pace: number): void {
  intervalMs = pace;
  if (timer !== undefined) restart();
}

/** The pace one step faster or slower than `current`, within the pace steps. */
export function nextSlideshowPace(current: number, direction: 'faster' | 'slower'): number {
  let nearest = 0;
  SLIDESHOW_STEPS_MS.forEach((step, index) => {
    if (Math.abs(step - current) < Math.abs((SLIDESHOW_STEPS_MS[nearest] ?? step) - current)) {
      nearest = index;
    }
  });
  const index = Math.min(
    SLIDESHOW_STEPS_MS.length - 1,
    Math.max(0, nearest + (direction === 'faster' ? -1 : 1)),
  );
  return SLIDESHOW_STEPS_MS[index] ?? current;
}

function restart(): void {
  if (timer !== undefined) clearInterval(timer);
  timer = setInterval(() => {
    if (advance?.() === true) return;
    stopSlideshow();
  }, intervalMs);
}
