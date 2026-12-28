import { createDragAssist, type DragAssist } from './drag-assist';
import type { DropModifiers } from './drag-drop';
import { createSpringLoader, DEFAULT_SPRING_LOAD_DELAY_MS, type SpringTarget } from './spring-load';

export interface PointerFileDropTarget {
  readonly onDragOver: (index: number | undefined, modifiers: DropModifiers) => boolean;
  readonly onDrop: (index: number | undefined, modifiers: DropModifiers) => void;
  /** What a drag resting here opens. */
  readonly springTarget?: (index: number | undefined) => SpringTarget | undefined;
}

export interface PointerFileDragSource {
  readonly index: number;
  readonly onStart: (index: number, modifiers: DropModifiers) => void;
  readonly onNativeDragOut: (index: number) => void | Promise<void>;
  readonly onCancel?: () => void;
  readonly effectForModifiers?: (modifiers: DropModifiers) => 'copy' | 'move';
}

const targets = new WeakMap<HTMLElement, PointerFileDropTarget>();
const EFFECT_INDICATOR_OFFSET_X = 14;
const EFFECT_INDICATOR_OFFSET_Y = 16;
let activeCleanup: (() => void) | undefined;
let suppressClick = false;
let clickSuppressionGeneration = 0;

function clearClickSuppression(): void {
  clickSuppressionGeneration += 1;
  suppressClick = false;
}

function suppressNextClick(releaseAfterEventLoop: boolean): void {
  const generation = ++clickSuppressionGeneration;
  suppressClick = true;
  if (!releaseAfterEventLoop) return;
  setTimeout(() => {
    if (clickSuppressionGeneration === generation) suppressClick = false;
  }, 0);
}

function modifiers(event: PointerEvent): DropModifiers {
  return { altKey: event.altKey, ctrlKey: event.ctrlKey, metaKey: event.metaKey };
}

function keyboardModifiers(event: KeyboardEvent): DropModifiers {
  return { altKey: event.altKey, ctrlKey: event.ctrlKey, metaKey: event.metaKey };
}

function targetAt(
  x: number,
  y: number,
):
  | {
      element: HTMLElement;
      target: PointerFileDropTarget;
      index: number | undefined;
    }
  | undefined {
  const hit = document.elementFromPoint?.(x, y);
  const root = hit?.closest<HTMLElement>('[data-file-drop-root]');
  if (root === undefined || root === null) return undefined;
  const target = targets.get(root);
  if (target === undefined) return undefined;
  const item = hit?.closest<HTMLElement>('[data-entry-index]');
  const rawIndex = item?.getAttribute('data-entry-index');
  const index = rawIndex === undefined || rawIndex === null ? undefined : Number(rawIndex);
  return { element: item ?? root, target, index: Number.isFinite(index) ? index : undefined };
}

export function registerPointerFileDropTarget(
  element: HTMLElement,
  target: PointerFileDropTarget,
): () => void {
  element.setAttribute('data-file-drop-root', '');
  targets.set(element, target);
  return () => targets.delete(element);
}

let springLoadDelay = (): number => DEFAULT_SPRING_LOAD_DELAY_MS;

/** Where the hover delay comes from; 0 turns spring-loading off. */
export function configureSpringLoading(delayMs: () => number): void {
  springLoadDelay = delayMs;
}

/** Auto-scroll and spring-loading, shared by in-app, browser and incoming OS drags. */
export const fileDragAssist: DragAssist = createDragAssist({
  spring: createSpringLoader(() => springLoadDelay()),
  springAt: (x, y) => {
    const resolved = targetAt(x, y);
    return resolved?.target.springTarget?.(resolved.index);
  },
});

export function beginPointerFileDrag(event: PointerEvent, source: PointerFileDragSource): void {
  if (event.button !== 0) return;
  // A fresh in-app press is always intentional. Clear native handoff suppression here so only a
  // click synthesized without a new pointerdown can be discarded when the WebView regains focus.
  clearClickSuppression();
  activeCleanup?.();
  const startX = event.clientX;
  const startY = event.clientY;
  const pointerId = event.pointerId;
  const viewport = (event.currentTarget as Element | null)?.closest<HTMLElement>(
    '.fm-directory-viewport, .fm-directory-grid-viewport',
  );
  let started = false;
  let highlighted: HTMLElement | undefined;
  let lastX = startX;
  let lastY = startY;
  let lastModifiers = modifiers(event);
  let effectIndicator: HTMLSpanElement | undefined;

  const setEffect = (effect?: 'copy' | 'move' | 'none'): void => {
    if (effect === undefined) {
      delete document.documentElement.dataset.fileDragEffect;
      effectIndicator?.remove();
      effectIndicator = undefined;
      return;
    }
    document.documentElement.dataset.fileDragEffect = effect;
    if (effect === 'none') {
      effectIndicator?.remove();
      effectIndicator = undefined;
      return;
    }
    effectIndicator ??= document.body.appendChild(document.createElement('span'));
    effectIndicator.className = `fm-file-drag-effect fm-file-drag-effect-${effect}`;
    effectIndicator.textContent = '';
    effectIndicator.style.left = `${lastX + EFFECT_INDICATOR_OFFSET_X}px`;
    effectIndicator.style.top = `${lastY + EFFECT_INDICATOR_OFFSET_Y}px`;
  };

  const highlight = (element?: HTMLElement): void => {
    if (highlighted === element) return;
    highlighted?.classList.remove('fm-drop-target');
    highlighted = element;
    highlighted?.classList.add('fm-drop-target');
  };
  const cleanup = (): void => {
    highlight();
    document.documentElement.classList.remove('fm-pointer-file-dragging');
    setEffect();
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', cancel);
    window.removeEventListener('pointerout', leaveWindow);
    window.removeEventListener('blur', leaveWindow);
    window.removeEventListener('keydown', modifierChange, true);
    window.removeEventListener('keyup', modifierChange);
    window.removeEventListener('scroll', scrolled, true);
    if (activeCleanup === cleanup) activeCleanup = undefined;
  };
  const start = (current: PointerEvent): boolean => {
    if (started) return true;
    if (Math.hypot(current.clientX - startX, current.clientY - startY) < 5) return false;
    started = true;
    source.onStart(source.index, modifiers(current));
    document.documentElement.classList.add('fm-pointer-file-dragging');
    return true;
  };
  const updateFeedback = (currentModifiers: DropModifiers): void => {
    if (lastX < 0 || lastY < 0 || lastX >= window.innerWidth || lastY >= window.innerHeight) {
      handOffToNative();
      return;
    }
    if ((document.elementFromPoint(lastX, lastY)?.closest('.fm-pane-status') ?? null) !== null) {
      handOffToNative();
      return;
    }
    fileDragAssist.move(lastX, lastY);
    const resolved = targetAt(lastX, lastY);
    const valid = resolved?.target.onDragOver(resolved.index, currentModifiers) === true;
    highlight(valid ? resolved?.element : undefined);
    setEffect(valid ? (source.effectForModifiers?.(currentModifiers) ?? 'move') : 'none');
  };
  const move = (current: PointerEvent): void => {
    if (current.pointerId !== pointerId || !start(current)) return;
    current.preventDefault();
    lastX = current.clientX;
    lastY = current.clientY;
    lastModifiers = modifiers(current);
    updateFeedback(lastModifiers);
  };
  const modifierChange = (current: KeyboardEvent): void => {
    if (!started) return;
    if (current.key === 'Escape') {
      current.preventDefault();
      current.stopImmediatePropagation();
      suppressNextClick(true);
      cleanup();
      void fileDragAssist.end(false);
      source.onCancel?.();
      return;
    }
    lastModifiers = keyboardModifiers(current);
    updateFeedback(lastModifiers);
  };
  const end = (current: PointerEvent): void => {
    if (current.pointerId !== pointerId) return;
    if (started) {
      const resolved = targetAt(current.clientX, current.clientY);
      const dropped = resolved?.target.onDragOver(resolved.index, modifiers(current)) === true;
      if (dropped) {
        resolved?.target.onDrop(resolved.index, modifiers(current));
      } else {
        source.onCancel?.();
      }
      void fileDragAssist.end(dropped);
      suppressNextClick(true);
    }
    cleanup();
  };
  const cancel = (current: PointerEvent): void => {
    if (current.pointerId === pointerId) {
      cleanup();
      if (started) {
        void fileDragAssist.end(false);
        source.onCancel?.();
      }
    }
  };
  const handOffToNative = (): void => {
    if (!started) return;
    // Native drag sessions may synthesize their click only after another application returns
    // control to this WebView, well beyond the current event loop turn.
    suppressNextClick(false);
    cleanup();
    void fileDragAssist.end(false);
    const previousOverflow = viewport?.style.overflowY;
    const lockedScrollTop = viewport?.scrollTop;
    const holdScroll = (event: Event): void => {
      event.stopImmediatePropagation();
      if (viewport !== null && viewport !== undefined && lockedScrollTop !== undefined) {
        viewport.scrollTop = lockedScrollTop;
      }
    };
    if (viewport !== null && viewport !== undefined) {
      // WebKit can auto-scroll a hidden overflow viewport during a native drag.
      viewport.addEventListener('scroll', holdScroll, true);
      viewport.style.overflowY = 'hidden';
    }
    const restoreScroll = (): void => {
      if (viewport !== null && viewport !== undefined) {
        viewport.removeEventListener('scroll', holdScroll, true);
        viewport.style.overflowY = previousOverflow ?? '';
      }
    };
    try {
      void Promise.resolve(source.onNativeDragOut(source.index)).finally(restoreScroll);
    } catch (error) {
      restoreScroll();
      throw error;
    }
  };
  const leaveWindow = (current: PointerEvent | Event): void => {
    if (current instanceof PointerEvent) {
      if (current.pointerId !== pointerId || current.relatedTarget !== null) return;
    }
    handOffToNative();
  };

  // Auto-scroll moves the content under a resting pointer.
  function scrolled(): void {
    if (started) updateFeedback(lastModifiers);
  }

  activeCleanup = cleanup;
  window.addEventListener('scroll', scrolled, true);
  window.addEventListener('pointermove', move, { passive: false });
  window.addEventListener('pointerup', end);
  window.addEventListener('pointercancel', cancel);
  window.addEventListener('pointerout', leaveWindow);
  window.addEventListener('blur', leaveWindow);
  window.addEventListener('keydown', modifierChange, true);
  window.addEventListener('keyup', modifierChange);
}

export function consumePointerFileDragClick(): boolean {
  const suppressed = suppressClick;
  if (suppressed) clearClickSuppression();
  return suppressed;
}
