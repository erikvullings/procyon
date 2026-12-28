/**
 * A dialog gives focus back to whatever opened it, but that element can be gone by then (a context
 * menu item, the row that was deleted), which leaves a keyboard or screen-reader user on the
 * page's body. This puts them back in the app (task 0530).
 */
const MODAL_SELECTOR = '.modal.active[aria-modal="true"], .fm-compare, .fm-file-viewer-lightbox';

export function createModalFocusFallback(focusDefault: () => void): () => void {
  let wasOpen = false;
  return () => {
    const open = document.querySelector(MODAL_SELECTOR) !== null;
    const closed = wasOpen && !open;
    wasOpen = open;
    if (!closed) return;
    // Two frames: after ModalPanel's own restore, which waits one.
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        const active = document.activeElement;
        if (active === null || active === document.body) focusDefault();
      });
    });
  };
}
