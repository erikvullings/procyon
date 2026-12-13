import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  nextSlideshowPace,
  SLIDESHOW_STEPS_MS,
  setSlideshowPace,
  slideshowRunning,
  startSlideshow,
  stopSlideshow,
} from './lightbox-slideshow';

describe('lightbox slideshow', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    stopSlideshow();
    vi.useRealTimers();
  });

  it('advances once per pace and stops at the end of the folder', () => {
    let remaining = 2;
    const next = vi.fn(() => {
      if (remaining === 0) return false;
      remaining -= 1;
      return true;
    });
    startSlideshow(next, 1000);
    expect(slideshowRunning()).toBe(true);
    vi.advanceTimersByTime(2000);
    expect(next).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(1000);
    expect(next).toHaveBeenCalledTimes(3);
    expect(slideshowRunning()).toBe(false);
  });

  it('stops when asked, and does not advance afterwards', () => {
    const next = vi.fn(() => true);
    startSlideshow(next, 1000);
    stopSlideshow();
    vi.advanceTimersByTime(3000);
    expect(next).not.toHaveBeenCalled();
  });

  it('a new pace applies to a running slideshow at once', () => {
    const next = vi.fn(() => true);
    startSlideshow(next, 4000);
    setSlideshowPace(1000);
    vi.advanceTimersByTime(1000);
    expect(next).toHaveBeenCalledTimes(1);
  });

  it('steps through the pace list and stops at both ends', () => {
    const slowest = SLIDESHOW_STEPS_MS.at(-1) ?? 0;
    expect(nextSlideshowPace(slowest, 'slower')).toBe(slowest);
    expect(nextSlideshowPace(SLIDESHOW_STEPS_MS[0] ?? 0, 'faster')).toBe(SLIDESHOW_STEPS_MS[0]);
    expect(nextSlideshowPace(4500, 'faster')).toBe(3000);
    expect(nextSlideshowPace(4500, 'slower')).toBe(6000);
  });
});
