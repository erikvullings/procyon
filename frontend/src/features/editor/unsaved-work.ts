/**
 * Unsaved editor text anywhere in this window, so that closing the page or the desktop window
 * asks first (tasks 0512 and 0513).
 */

type UnsavedSource = () => boolean;

const sources = new Set<UnsavedSource>();

/** Registers something holding unsaved text; returns its removal. */
export function addUnsavedSource(isDirty: UnsavedSource): () => void {
  const source = () => isDirty();
  sources.add(source);
  return () => {
    sources.delete(source);
  };
}

export function hasUnsavedWork(): boolean {
  return [...sources].some((isDirty) => isDirty());
}

export interface UnsavedGuard {
  /** Tells the host when the answer changed. */
  sync(): void;
  dispose(): void;
}

/**
 * Guards a page unload, and reports to `report` for hosts whose window closes without one (the
 * desktop shell). The first `sync` always reports, so a reloaded page resets what the host holds.
 */
export function guardUnsavedWork(report: (dirty: boolean) => void): UnsavedGuard {
  let reported: boolean | undefined;
  const unload = (event: BeforeUnloadEvent) => {
    if (hasUnsavedWork()) event.preventDefault();
  };
  window.addEventListener('beforeunload', unload);
  return {
    sync: () => {
      const dirty = hasUnsavedWork();
      if (dirty === reported) return;
      reported = dirty;
      report(dirty);
    },
    dispose: () => window.removeEventListener('beforeunload', unload),
  };
}
