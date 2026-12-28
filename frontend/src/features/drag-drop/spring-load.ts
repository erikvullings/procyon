/** Spring-loaded folders: hovering a folder, tab or breadcrumb during a drag opens it (task 0528). */

export const DEFAULT_SPRING_LOAD_DELAY_MS = 700;
/** How far the pointer must move after one opening before the next can be armed. */
const REARM_DISTANCE = 4;

export interface SpringTarget {
  /** Identifies what is hovered; the delay restarts when it changes. */
  readonly key: string;
  /** What `open` changes (a pane tab's location, a pane's active tab): restored once. */
  readonly scope: string;
  /** Opens the target and returns how to go back. */
  readonly open: () => () => void | Promise<void>;
}

export interface SpringLoader {
  readonly hover: (target: SpringTarget | undefined, x: number, y: number) => void;
  /** The drag is over: without a drop, everything it opened is closed again. */
  readonly end: (dropped: boolean) => Promise<void>;
}

export function createSpringLoader(delayMs: () => number): SpringLoader {
  let armedKey: string | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let openedAt: { x: number; y: number } | undefined;
  let restores = new Map<string, () => void | Promise<void>>();

  const disarm = (): void => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    armedKey = undefined;
  };

  return {
    hover(target, x, y) {
      if (openedAt !== undefined) {
        if (Math.hypot(x - openedAt.x, y - openedAt.y) <= REARM_DISTANCE) return;
        openedAt = undefined;
        armedKey = undefined;
      }
      if (target?.key === armedKey) return;
      disarm();
      const delay = delayMs();
      if (target === undefined || delay <= 0) return;
      armedKey = target.key;
      timer = setTimeout(() => {
        timer = undefined;
        openedAt = { x, y };
        const restore = target.open();
        if (!restores.has(target.scope)) restores.set(target.scope, restore);
      }, delay);
    },

    async end(dropped) {
      disarm();
      openedAt = undefined;
      const pending = [...restores.values()].reverse();
      restores = new Map();
      if (dropped) return;
      for (const restore of pending) await restore();
    },
  };
}
