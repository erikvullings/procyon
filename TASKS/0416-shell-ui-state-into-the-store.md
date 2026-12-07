# 0416 Move the shell's UI state into the store (one state mechanism)

Status: done
Priority: high
Subsystem: frontend
Depends on: 0290

## Context

ADR 0007 says shared UI state lives in one Meiosis tree. `app/shell-state.ts` (`createShellState`)
is a second mechanism: ~200 mutable fields that `app-shell.ts` (~290 assignments) and nine
`*-wiring.ts` files write, handed to controllers as ~200 getter lambdas (`getX: () => shellState.x`,
`globalKeydownHandlerContext` alone ~77). The chosen direction is ADR 0007 option (a): move shell UI
state into the tree as typed slices with patch-returning actions, rather than legitimising the bag.

## Acceptance Criteria

- Shared shell UI state is a slice of `AppState` with a patch creator in `state/reducers.ts`, an
  action in `state/actions.ts`, and tests, one slice per commit.
- Controllers receive the slice plus an update function, not a getter per field.
- The line between tree state and local state is documented (ADR 0007 note).
- Each slice leaves the full frontend suite green.

## Implementation Notes

The line drawn (also recorded in ADR 0007):

- **In the tree**: values that more than one module reads or that drive what is drawn and that
  survive a redraw: dialog and overlay open/closed switches, availability flags, request payloads
  of modal dialogs, tab and pane UI state, selections of lists shown in several places.
- **Stays local to the shell/controller**: DOM element refs, timers and intervals, in-flight
  `AbortController`s, animation-frame handles, subscription disposers, controller instances, and
  caches keyed by tab that exist only to avoid recomputation (`sortedEntries`, `filteredEntries`,
  loaders). They are not state in ADR 0007's sense (nobody renders them).

Updates stay synchronous: the shell applies patches with `applyAppPatches` to `shellState.appState`
(the existing pattern for the player, clipboard and baskets), not through the frame-batched
`createAppStore`, because dialog code opens a dialog and reads it back in the same tick.

### Slice 1 (done): overlays

`AppState.overlays: Record<OverlayId, boolean>` for `about`, `activity`, `checksum`,
`commandPalette`, `connectionsManager`, `duplicates`, `shortcutsHelp`, `syncProfiles`,
`walkthroughs`. `overlayPatch` / `setOverlay` action; `app/overlays.ts` has `isOverlayOpen` and
`setOverlay` over the shell's `appState`. Nine `shellState.*Open` fields and ~70 reads/writes
(`app-shell.ts`, `dialogs-wiring.ts`) were migrated by script.

### Slices 2-5 (done)

Each is a typed `AppState` slice, a patch creator in `reducers.ts` (value-replacing, `() => value`,
so Maps, arrays and payloads never merge) and a `app/*.ts` accessor/setter pair over the shell's
`appState` (sync, no-op when the value is identical). `createShellState` now creates a placeholder
tree; `oninit` re-keys it (`runtimePatch`) instead of replacing it.

- `capabilities` (`app/capabilities.ts`): the ten availability/support flags.
- `requests` (`app/requests.ts`): the plain-data dialog/menu payloads (`*Request`, `pendingConflict`,
  `closeTabConfirmation`, `contextMenu`, `clipboardMessage`).
- `environment` and `panels` (`app/panels.ts`): host lists (volumes, connections, locations, actions,
  workspace summaries, errors, tag summary); find-files, comparison, checksum, duplicate, snapshot,
  link-doctor, music-duplicates, notes, interrupted transfers and the operations centre.
- `ui` (`app/panels.ts`): theme, settings, settings dialog, toolbar, app update, walkthroughs,
  keybinding/runtime kind, platform, runtime capabilities, entry-format settings, tree sidebar state,
  drag session.

### Slices 6-9 (done)

- `ui.workspace`: the workspace projection, read once into a local per function (stale-after-await
  sites re-read `ui(shellState).workspace`, e.g. the optimistic active-pane revert). Tests that build
  bare shells use `app/test-app-state.ts` (`appStateWithWorkspace`).
- `dismissedOperationIds`, `answeredSpaceShortfalls`, `unavailableLocations`: immutable Sets in the
  tree; every change copies the Set. Dismissed ids load from storage in `createShellState`.
- Confirmations: `requests.operationConfirmation` / `requests.permanentDelete` hold the payload; the
  resolvers stay on `shellState` as `settleOperationConfirmation` / `settlePermanentDelete`.
- `panels.imageMapState`.

### Getter walls (done)

Controller contexts no longer carry a getter per field. Each context has one `state(): XState`
(an exported readonly interface next to the controller) holding the live values it reads, plus the
actions and genuine callbacks. The shell builds `state` from the accessors (`ui`, `panels`,
`environment`, `requests`, `capabilities`, `isOverlayOpen`) or the local per-tab caches; values that
are costly or that tests assert are never read use a lazy `get` in the literal. Converted:
global keydown handler, native menu dispatch, workspace, tab, settings, find-files, comparison,
sync-profile, checksum, action-command, backend-event, pane-content, app-dialogs, snapshot,
link-doctor, music-duplicates and notes controllers. Lookups that take an argument
(`getViewer(paneId)`, `getConnection(id)`, `getEditorLinkHandlers(...)`, `getGallery(...)`) stay
functions: they are queries, not pass-through reads.

Tests build a `state` value instead of dozens of getters; one-off changes after construction use
`patchContextState` (`app/test-app-state.ts`), or the test's own `makeContext` splits overrides into
state and context members.

## Agent Notes

- Status: done for the acceptance criteria. `shellState` is down to ~113 fields; the rest are DOM
  refs, timers, controller instances and the per-tab derivation caches the ADR 0007 note keeps local.
- Remaining single-getter dependencies, left on purpose: player `getState`, navigation
  `getWorkspace` / `getShowGitStatusColumn`, synced-browsing `getWorkspace`. One lazy read each, no
  wall; a one-field `state()` would add indirection only.
- Not moved: per-tab maps (`directories`, `selections`, `*ByTab`, `quickFilter*`,
  `advancedFilters`, `filteredEntries`, `sortedEntries`) stay local as derivation caches.
- `state()` allocates a small object per call; hot handlers (keyboard) call it a few times per key.
  `registeredActions` in the keyboard state is a lazy getter because building it is not free.
- Tooling note for a follow-up of the same shape: the conversion was scripted (interface member to
  state field, `ctx.getX()` to `ctx.state().x`, shell literal regrouped); `tsc` finds every miss.
- Narrowing gotcha: `if (ui(s).x !== undefined) ui(s).x.y` does not narrow; hoist `const x = ui(s).x`.
- Under heavy machine load timing tests (million-entry mock directory, benchmarks, quick-filter,
  large-directory type-to-select) time out; they pass alone and on a quiet machine.
