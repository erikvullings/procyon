# 0414 Close the client seam: window host and terminal behind FileManagerClient

Status: done
Priority: high
Subsystem: frontend
Depends on: none

## Context

Spec §3 rule 1 says components depend only on `FileManagerClient`, never on Tauri APIs. Five
non-adapter modules imported `@tauri-apps` directly: `app/app-shell.ts` (native menu, window
controls, window decorations), `app/viewer-window.ts` (close), `features/terminal/terminal-client.ts`
(a second, Tauri-only 20-method client that duplicated `decideFileApproval`,
`listAgentCheckpoints` and `rewindAgentFiles` from `SemanticClient`),
`features/diagnostics/diagnostics-view.ts` (`open_devtools`) and
`features/preview/lightbox-fullscreen.ts` (window full screen). Tests mocked `@tauri-apps/api/core`
globally to observe them.

## Acceptance Criteria

- `FileManagerClient` exposes `windowHost: WindowHostClient` and `terminal: TerminalClient`.
- All three adapters implement both; browser hosts no-op cosmetic window calls and reject
  desktop-only calls with `desktopHostRequiredError`; the mock records calls for tests.
- No module outside `api/client` and `api/events` imports `@tauri-apps/*` (static or dynamic);
  `import-boundaries.test.ts` fails otherwise.
- The three duplicated terminal methods are gone; the drawer takes them from `SemanticClient` via
  an `agentFiles` attr.
- Shell tests observe the native menu and window controls through `MockWindowHost`, not
  `vi.mock('@tauri-apps/...')`.

## Implementation Notes

- `api/client/window-host-client.ts`, `terminal-client.ts` (interfaces), `tauri-window-host.ts`,
  `tauri-terminal-client.ts`, `browser-window-host.ts` (http + base of the mock),
  `mock-window-host.ts`, `mock-terminal-client.ts`.
- Nested properties (like `connection`), not flat methods: `terminal.open` / `close` / `write` are
  too generic for the composite. `setWindowTitle` / `setWindowChrome` moved from `ConnectionClient`
  onto `windowHost` and are now required (browser hosts implement them).
- Terminal assist DTO types moved to `models/terminal.ts` (re-exported from
  `features/terminal/terminal-assist.ts` and `command-effects.ts`) so `api/client` does not import
  from `features`.
- Boundary rule decision: `api/events/tauri-event-stream.ts` is the event half of the Tauri adapter,
  so `@tauri-apps` is allowed under `src/api/client` and `src/api/events` only.
- The lightbox gets `windowHost` through `FileViewerAttrs`; `hasNativeWindow` selects window vs
  element full screen.

## Agent Notes

- Done: all of the above. Full frontend suite, tsc and Biome green.
- Not verified: behaviour inside a real Tauri window (no desktop run); the Tauri paths are covered
  only by the adapter unit tests and unchanged `invoke` command names. The native-menu
  initialisation order (decorations, window handle, subscribe) was preserved.
- `terminal-drawer.test.ts` still builds partial `TerminalClient` fakes with `vi.fn()` (needed to
  assert on individual calls); the mock adapter is covered by `window-host-client.test.ts`. Moving
  the drawer tests wholesale to `MockTerminalClient` was not done.
