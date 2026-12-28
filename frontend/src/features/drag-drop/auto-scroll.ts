/** Scrolling a list while a drag rests near its top or bottom edge (task 0528). */

export const EDGE_ZONE = 40;
const SPEED_PER_PIXEL = 0.6;

/** Pixels to scroll per animation frame: negative towards the start, positive towards the end. */
export function edgeScrollSpeed(position: number, start: number, end: number): number {
  if (position < start || position > end) return 0;
  const fromStart = position - start;
  const fromEnd = end - position;
  const distance = Math.min(fromStart, fromEnd);
  if (distance >= EDGE_ZONE) return 0;
  const speed = (EDGE_ZONE - distance) * SPEED_PER_PIXEL;
  return fromStart <= fromEnd ? -speed : speed;
}

function scrollableAncestor(element: Element | null): HTMLElement | undefined {
  for (let current = element; current !== null; current = current.parentElement) {
    if (!(current instanceof HTMLElement) || current.scrollHeight <= current.clientHeight) continue;
    const overflow = getComputedStyle(current).overflowY;
    if (overflow === 'auto' || overflow === 'scroll') return current;
  }
  return undefined;
}

export interface FrameScheduler {
  readonly requestFrame: (callback: () => void) => number;
  readonly cancelFrame: (handle: number) => void;
}

export interface AutoScroller {
  /** The drag is now over `hit`, at viewport height `y`. */
  readonly update: (hit: Element | null, y: number) => void;
  readonly stop: () => void;
}

export function createAutoScroller(
  frames: FrameScheduler = {
    requestFrame: (callback) => requestAnimationFrame(callback),
    cancelFrame: (handle) => cancelAnimationFrame(handle),
  },
): AutoScroller {
  let container: HTMLElement | undefined;
  let speed = 0;
  let frame: number | undefined;

  const step = (): void => {
    frame = undefined;
    if (container === undefined || speed === 0) return;
    container.scrollTop += speed;
    frame = frames.requestFrame(step);
  };
  const stop = (): void => {
    speed = 0;
    container = undefined;
    if (frame !== undefined) frames.cancelFrame(frame);
    frame = undefined;
  };

  return {
    update(hit, y) {
      const next = scrollableAncestor(hit);
      const bounds = next?.getBoundingClientRect();
      const nextSpeed = bounds === undefined ? 0 : edgeScrollSpeed(y, bounds.top, bounds.bottom);
      if (next === undefined || nextSpeed === 0) {
        stop();
        return;
      }
      container = next;
      speed = nextSpeed;
      frame ??= frames.requestFrame(step);
    },
    stop,
  };
}
