# 0417 Split AppShell: directory view model, window host, dialog host

Status: done
Priority: medium
Subsystem: frontend
Depends on: 0414, 0416

## Context

`app/app-shell.ts` had regrown to 6,248 lines (0290's target was under 4,800) and
`app-shell.test.ts` to 8,372. Three separable concerns were inline: the pure directory view
derivation (sort, quick filter incl. the recursive scope, delta application, selection
reconciliation), the window chrome (title bar drag, Windows in-page title bar, native menu sync),
and the table of request dialogs in `view()`.

## Acceptance Criteria

- A `directory-view-model` module with direct unit tests (sorting, quick filter incl. recursive,
  directory delta application, selection reconciliation) and `moveTabState` out of the shell.
- A `window-host` module over `WindowHostClient` (0414) with tests.
- A dialog host (`{ id, when?, render }` table) for the shell's dialogs, with a test.
- `app-shell.ts` composes these; coverage is moved or added, not deleted.

## Implementation Notes

- `app/directory-view-model.ts`: `createDirectoryViewModel(deps)` (caches and settings come in as
  explicit deps), plus pure `frontendSort`, `sortLabel`, `applyEntryDelta`,
  `reconcileSelectionAfterEntryChange(ctx, ...)`. The shell passes its per-tab maps (those stay
  local: caches, not shared state, see ADR 0007 note).
- `app/tab-state-move.ts`: `moveTabState(shellState, source, target, tabId)`.
- `app/window-host.ts`: `createWindowHost({ host, state, menuContext, openAbout, redraw })`.
- `app/shell-chrome.ts`: `ShellDialog` table, `renderShellDialogs`, and `requestDialogs(ctx)` for
  the eleven request/overlay dialogs (snapshot, geo x3, diff, sync x2, split, combine, attributes,
  image metadata, playlist). `when` is optional because these components decide their own
  visibility from their `request` attr; forcing a condition would change mount timing.

### Second pass (done)

- `app/shell-overlays.ts`: `shellOverlays(ctx)` is the dialog-host table for everything drawn after
  the workspace (terminal drawer, clipboard message, command palette, semantic enrolment, context
  menu, shortcuts help, about, update, insufficient space, `renderAppDialogs`, checksum, duplicates);
  `shellIntro(ctx)` for model discovery, walkthrough panel and invitation. `when` carries the old
  inline conditions. `view()` composes `renderShellDialogs([...shellIntro, ...])` and the request
  dialogs.
- `app/backend-event-context.ts`: `createBackendEventContext(deps)`.
- `app/window-activity.ts`: focus/visibility revalidation, volume poll and cache-stats timers behind
  `start()` / `stop()`.
- `app/workspace-sync.ts`: `replaceWorkspace`, `applyRemoteWorkspaceSnapshot`, `resyncWorkspace`.
- `app/terminal-host-bridge.ts`: terminal follow-folder, completion names, model list, pane context.
- `swapPaneTabSets` now lives in `app/tab-state-move.ts` (one generic helper instead of six copies).
- Every new module has direct tests (`shell-overlays`, `backend-event-context`, `window-activity`,
  `workspace-sync`, `terminal-host-bridge`, `tab-state-move`).

## Agent Notes

- Status: done. `app-shell.ts` 5,775 -> 4,731 lines (target < 4,800).
- The full-mount tests in `app-shell.test.ts` stay: the two focus tests also prove
  `windowActivity.start()` is wired. No shell test was deleted; the extracted logic got new unit
  tests instead. A per-test review to drop shell tests that only re-prove unit-tested logic was not
  done.
- Not extracted: the toolbar (~800 lines of `view()`), `paneContentBuilderContext` (~270 lines of
  pass-through to the pane content builder) and the navigation/tab handlers. They read many `view()`
  locals; the toolbar is the next obvious module.
- The `shellOverlays` context takes this render's values (`contextMenu`, `currentSettings`, ...) so
  behaviour matches the old inline code; the table is rebuilt on every `view()`.
- The terminal bridge keeps the global `configureChatModelName` side effect at construction, as the
  inline code did at shell setup.
- No real desktop (Tauri) run was done for the terminal drawer or window focus paths; covered by
  jsdom tests only.
