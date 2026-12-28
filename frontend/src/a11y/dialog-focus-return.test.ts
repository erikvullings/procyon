/**
 * Focus return (task 0530). `ModalPanel` gives focus back to whatever opened it (covered in
 * `app/modal-focus-fallback.test.ts`), so a component gets that for free by using it. Anything that
 * builds its own dialog has to do it itself; this keeps that list short and each entry accounted for.
 */
import { describe, expect, it } from 'vitest';

const sources = import.meta.glob<string>(
  ['../{app,components,features}/**/*.ts', '!**/*.test.ts'],
  {
    query: '?raw',
    import: 'default',
    eager: true,
  },
);

/** Own dialog markup, and where its focus return is tested. */
const OWN_DIALOGS: Readonly<Record<string, string>> = {
  '../app/app-shell.ts': 'settings (settings-wiring) and the workspace switcher disclosure',
  '../features/culling/compare-view.ts': 'compare-view.test.ts',
  '../features/preview/file-viewer.ts': 'file-viewer.test.ts (lightbox)',
  '../features/terminal/terminal-drawer.ts': 'a drawer, closed by its own toggle',
  // Inline confirmations inside a dialog or panel that keeps the focus.
  '../features/connections/connection-editor.ts': 'inline, inside a ModalPanel',
  '../features/file-diff/close-guard.ts': 'inline, inside a ModalPanel',
  '../features/photos/faces-view.ts': 'inline confirmation',
  '../features/settings/agent-lessons-panel.ts': 'inline confirmation',
  '../features/settings/app-update-settings.ts': 'inline confirmation',
};

describe('dialogs return focus', () => {
  it('uses ModalPanel, or is listed with its own focus return', () => {
    const own = Object.entries(sources)
      .filter(([, source]) => /role: '(alert)?dialog'/.test(source))
      .filter(([, source]) => !/\b(Lazy)?ModalPanel\b/.test(source))
      .map(([path]) => path);

    expect(own.filter((path) => OWN_DIALOGS[path] === undefined)).toEqual([]);
  });

  it('never turns ModalPanel focus return off', () => {
    const off = Object.entries(sources)
      .filter(([, source]) => source.includes('restoreFocus: false'))
      .map(([path]) => path);

    expect(off).toEqual([]);
  });
});
