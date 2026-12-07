# 0417 Split AppShell: directory view model, window host, dialog host

Status: in progress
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

## Agent Notes

- Status: partial, no further F2 work after the first pass. `app-shell.ts` 6,248 -> 5,747 lines (slices 2-5 of 0416 added accessor calls) (target in 0290 was < 4,800; not reached).
- Done: directory view model (+delta, selection reconcile), `moveTabState`, window host, and the
  request-dialog group of the dialog host.
- Not done: the other ~22 inline dialogs/views in `view()` (command palette, context menu, about,
  checksum/duplicate dialogs, walkthroughs, knowledge/semantic panels, operation dialogs via
  `renderAppDialogs`, ...). They read many closure locals and, until 0416 lands more slices, would
  need the same getter walls the 0416 migration is meant to remove. Move them after that.
- Tests were not moved out of `app-shell.test.ts` (still 8,372 lines): those tests mount the whole
  shell, so they are integration tests that remain valid. Instead the extracted logic got new
  direct unit tests (`directory-view-model.test.ts` 16 cases, `tab-state-move.test.ts`,
  `window-host.test.ts`, `shell-chrome.test.ts`). A follow-up could delete shell-level tests that
  only exercise what is now unit-tested; that needs a per-test review not done here.
- The Windows title bar and native-menu code paths are covered by `window-host.test.ts` with the
  mock host; no real Windows or macOS desktop run was done.
