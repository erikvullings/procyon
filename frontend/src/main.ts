import 'mithril-materialized/core.css';
import 'mithril-materialized/forms.css';
import 'mithril-materialized/components.css';
import 'mithril-materialized/utilities.css';
import 'mithril-materialized/presets/compact-minimal.css';
import './themes/theme.css';
import './themes/checkboxes.css';
import './themes/mithril-materialized-procyon.css';
import './themes/forced-colors.css';

import m from 'mithril';

import { installGlobalInputDefaults } from './a11y/global-input-defaults';
import { createFileManagerClient } from './api/client/create-client';
import { AppShell } from './app/app-shell';
import { CaptureWindow, isCaptureWindow } from './app/capture-window';
import { SessionTokenGate } from './app/session-token-gate';
import { ViewerWindow } from './app/viewer-window';
import { installFrontendDiagnostics } from './features/diagnostics/frontend-diagnostics';
import { decodeViewerRequest } from './features/preview/viewer-window';
import { loadStartupLocale } from './i18n';
import { applyActiveTheme } from './themes/apply-theme';
import { installWindowBlurMarker } from './themes/window-focus';
import { resolveRuntimeKind } from './utilities/runtime';

// Paint the right palette before the first frame; settings refine it once loaded.
applyActiveTheme('auto');
installWindowBlurMarker();

const runtime = resolveRuntimeKind(import.meta.env.VITE_RUNTIME);
const client = createFileManagerClient(runtime);
const frontendDiagnostics = installFrontendDiagnostics(client, {
  deferUntilReady: runtime === 'http',
});

installGlobalInputDefaults();

const root = document.getElementById('app');
if (root === null) {
  throw new Error('index.html is missing the #app mount point');
}
root.dataset.mmPreset = 'compact-minimal';

// Only the HTTP runtime talks to fm-server's authenticated `/api/v1`
// surface (task 0064); the mock and Tauri runtimes have no session token to
// collect, so they mount `AppShell` directly.
// A `?viewer=` URL is a separate Lister window (viewer-in-own-window setting): it mounts only the
// F3 viewer for that one file instead of the full app shell. `?capture=1` is the desktop quick
// capture window.
const viewerRequest = decodeViewerRequest(globalThis.location.search);
const captureWindow = isCaptureWindow(globalThis.location.search);
const mainView = (): m.Children => {
  if (captureWindow) return m(CaptureWindow, { client });
  return viewerRequest === undefined
    ? m(AppShell, { runtime, client })
    : m(ViewerWindow, { client, request: viewerRequest });
};

// Mount in the language of the last session, so the first frame is not English (task 0490).
// If that catalogue cannot load, the app still mounts in English.
void loadStartupLocale()
  .catch((error: unknown) => {
    console.warn('Could not load the saved locale; starting in English.', error);
  })
  .then(() => {
    m.mount(root, {
      view: () =>
        runtime === 'http'
          ? m(SessionTokenGate, {
              children: mainView,
              onReady: frontendDiagnostics.flush,
            })
          : mainView(),
    });
  });

if (import.meta.hot !== undefined) {
  import.meta.hot.dispose(() => {
    m.mount(root, null);
    frontendDiagnostics.uninstall();
    client.disconnect();
  });
}
