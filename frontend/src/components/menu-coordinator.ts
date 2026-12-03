import m from 'mithril';

/**
 * One place that knows which popup menus are open (favourites, view and sort, the workspace
 * switcher, background activity, breadcrumb subfolders), so opening one - or any dialog, shortcut
 * or native-menu command - closes the others instead of leaving them stacked.
 */
const menus = new Map<object, () => void>();

/** Registers a menu group under `owner`; `close` shuts every menu of the group. Returns the unregister. */
export function registerMenus(owner: object, close: () => void): () => void {
  menus.set(owner, close);
  return () => {
    menus.delete(owner);
  };
}

/** Closes every registered menu, except those of `except` (the group about to open one itself). */
export function closeAllMenus(except?: object): void {
  for (const [owner, close] of menus) {
    if (owner !== except) close();
  }
  m.redraw();
}

function hasModal(doc: Document): boolean {
  return doc.querySelector('.modal.active') !== null;
}

/** Closes the menus whenever a dialog opens, however it was opened. Returns a stop function. */
export function installModalMenuCloser(doc: Document = document): () => void {
  let open = hasModal(doc);
  const observer = new MutationObserver(() => {
    const now = hasModal(doc);
    if (now && !open) closeAllMenus();
    open = now;
  });
  observer.observe(doc.body, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ['class'],
  });
  return () => observer.disconnect();
}
