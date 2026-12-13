import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  changeSlideshowSpeed,
  SLIDESHOW_STEPS_MS,
  slideshowIntervalMs,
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
    while (slideshowIntervalMs() > SLIDESHOW_STEPS_MS[4]!) changeSlideshowSpeed('faster');
    vi.useRealTimers();
  });

  it('advances once per pace step and stops at the end of the folder', () => {
    let remaining = 2;
    const next = vi.fn(() => {
      if (remaining === 0) return false;
      remaining -= 1;
      return true;
    });
    startSlideshow(next);
    expect(slideshowRunning()).toBe(true);
    vi.advanceTimersByTime(slideshowIntervalMs() * 2);
    expect(next).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(slideshowIntervalMs());
    expect(next).toHaveBeenCalledTimes(3);
    expect(slideshowRunning()).toBe(false);
  });

  it('stops when asked, and does not advance afterwards', () => {
    const next = vi.fn(() => true);
    startSlideshow(next);
    stopSlideshow();
    vi.advanceTimersByTime(slideshowIntervalMs() * 3);
    expect(next).not.toHaveBeenCalled();
  });

  it('changes pace one step at a time, within the limits', () => {
    const start = slideshowIntervalMs();
    changeSlideshowSpeed('slower');
    expect(slideshowIntervalMs()).toBeGreaterThan(start);
    changeSlideshowSpeed('faster');
    expect(slideshowIntervalMs()).toBe(start);
    for (let index = 0; index < 20; index += 1) changeSlideshowSpeed('slower');
    expect(slideshowIntervalMs()).toBe(SLIDESHOW_STEPS_MS.at(-1));
  });
});
