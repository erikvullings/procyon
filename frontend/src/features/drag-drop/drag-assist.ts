/** What happens while a drag rests over the app: auto-scroll and spring-loading (task 0528). */

import type { NativeDragEvent } from '../../api/client/client-types';
import { type AutoScroller, createAutoScroller } from './auto-scroll';
import type { SpringLoader, SpringTarget } from './spring-load';

export interface DragAssist {
  /** A drag is over this viewport point. */
  readonly move: (x: number, y: number) => void;
  /** The drag left the window, but has not ended. */
  readonly leave: () => void;
  readonly end: (dropped: boolean) => Promise<void>;
}

export function createDragAssist(options: {
  readonly spring: SpringLoader;
  readonly springAt: (x: number, y: number) => SpringTarget | undefined;
  readonly scroller?: AutoScroller;
}): DragAssist {
  const scroller = options.scroller ?? createAutoScroller();
  const leave = (): void => {
    scroller.stop();
    options.spring.hover(undefined, 0, 0);
  };
  return {
    move(x, y) {
      // Not every test DOM implements hit testing.
      scroller.update(document.elementFromPoint?.(x, y) ?? null, y);
      options.spring.hover(options.springAt(x, y), x, y);
    },
    leave,
    end(dropped) {
      scroller.stop();
      return options.spring.end(dropped);
    },
  };
}

/**
 * Feeds OS drags the desktop host reports, in physical pixels, to `assist`. A drop that reaches a
 * target ends the drag through the DOM event it raises; `settled` closes whatever it did not.
 */
export function createNativeDragFeed(
  assist: DragAssist,
  scale: () => number = () => window.devicePixelRatio || 1,
): (event: NativeDragEvent) => void {
  // No pointer events arrive while the drag lasts: the first one after it left says it is over.
  const gone = (): void => void assist.end(false);
  return (event) => {
    window.removeEventListener('pointermove', gone);
    if (event.type === 'over') {
      assist.move(event.position.x / scale(), event.position.y / scale());
    } else if (event.type === 'settled') {
      void assist.end(false);
    } else {
      assist.leave();
      if (event.type === 'leave') {
        window.addEventListener('pointermove', gone, { once: true });
      }
    }
  };
}

const DRAG_TYPES = ['Files', 'application/x-fm-locations', 'text/uri-list', 'text/plain'];

/** Feeds browser drag events to `assist`; returns how to stop. */
export function trackHtml5FileDrags(assist: DragAssist): () => void {
  let active = false;
  const finish = (dropped: boolean): void => {
    active = false;
    void assist.end(dropped);
  };
  const sourceEnded = (): void => {
    if (active) finish(false);
  };
  const dragStart = (event: Event): void => {
    // A row scrolled or navigated away no longer bubbles its `dragend` to the document.
    event.target?.addEventListener('dragend', sourceEnded, { once: true });
  };
  const dragOver = (event: Event): void => {
    const { clientX, clientY, dataTransfer } = event as DragEvent;
    if (!DRAG_TYPES.some((type) => dataTransfer?.types.includes(type))) return;
    active = true;
    assist.move(clientX, clientY);
  };
  const drop = (): void => finish(true);
  const dragLeave = (event: Event): void => {
    const { clientX, clientY, relatedTarget } = event as DragEvent;
    // WebKit omits `relatedTarget` inside the window too, so the coordinates decide.
    const outside =
      clientX <= 0 || clientY <= 0 || clientX >= window.innerWidth || clientY >= window.innerHeight;
    if (active && relatedTarget === null && outside) assist.leave();
  };
  // No pointer events arrive during a browser drag: the first one says it is over.
  const pointerMove = (): void => {
    if (active) finish(false);
  };

  document.addEventListener('dragstart', dragStart, true);
  document.addEventListener('dragover', dragOver, true);
  document.addEventListener('drop', drop, true);
  document.addEventListener('dragleave', dragLeave, true);
  window.addEventListener('pointermove', pointerMove, true);
  return () => {
    document.removeEventListener('dragstart', dragStart, true);
    document.removeEventListener('dragover', dragOver, true);
    document.removeEventListener('drop', drop, true);
    document.removeEventListener('dragleave', dragLeave, true);
    window.removeEventListener('pointermove', pointerMove, true);
  };
}
