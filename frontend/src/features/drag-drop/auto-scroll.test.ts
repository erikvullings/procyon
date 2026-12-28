import { describe, expect, it, vi } from 'vitest';

import { createAutoScroller, edgeScrollSpeed } from './auto-scroll';

describe('edgeScrollSpeed', () => {
  it('is zero away from the edges', () => {
    expect(edgeScrollSpeed(100, 0, 200)).toBe(0);
    expect(edgeScrollSpeed(40, 0, 200)).toBe(0);
    expect(edgeScrollSpeed(160, 0, 200)).toBe(0);
  });

  it('grows with the proximity to either edge', () => {
    expect(edgeScrollSpeed(30, 0, 200)).toBeCloseTo(-6);
    expect(edgeScrollSpeed(0, 0, 200)).toBeCloseTo(-24);
    expect(edgeScrollSpeed(190, 0, 200)).toBeCloseTo(18);
  });

  it('is zero outside the container', () => {
    expect(edgeScrollSpeed(-1, 0, 200)).toBe(0);
    expect(edgeScrollSpeed(201, 0, 200)).toBe(0);
  });

  it('prefers the nearer edge of a container shorter than two zones', () => {
    expect(edgeScrollSpeed(10, 0, 50)).toBeLessThan(0);
    expect(edgeScrollSpeed(45, 0, 50)).toBeGreaterThan(0);
  });
});

function scrollable(): HTMLElement {
  const element = document.createElement('div');
  element.style.overflowY = 'auto';
  Object.defineProperty(element, 'scrollHeight', { value: 1000 });
  Object.defineProperty(element, 'clientHeight', { value: 200 });
  element.getBoundingClientRect = () => ({ top: 0, bottom: 200 }) as DOMRect;
  return element;
}

describe('createAutoScroller', () => {
  it('scrolls the scrollable ancestor every frame until stopped', () => {
    const frames: Array<() => void> = [];
    const scroller = createAutoScroller({
      requestFrame: (callback) => frames.push(callback),
      cancelFrame: vi.fn(),
    });
    const container = scrollable();
    const row = container.appendChild(document.createElement('div'));
    document.body.append(container);

    scroller.update(row, 190);
    frames.shift()?.();
    frames.shift()?.();
    expect(container.scrollTop).toBeCloseTo(36);

    scroller.stop();
    frames.shift()?.();
    expect(container.scrollTop).toBeCloseTo(36);
    container.remove();
  });

  it('does nothing over content that cannot scroll', () => {
    const requestFrame = vi.fn();
    const scroller = createAutoScroller({ requestFrame, cancelFrame: vi.fn() });
    scroller.update(document.createElement('div'), 1);
    expect(requestFrame).not.toHaveBeenCalled();
  });
});
