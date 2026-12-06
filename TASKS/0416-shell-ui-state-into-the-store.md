# 0416 Move the shell's UI state into the store (one state mechanism)

Status: in progress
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

## Agent Notes

- Done: slice 1 only. Everything else in `createShellState` is still in the bag.
- Not done, in suggested order (each is its own green commit):
  1. Availability flags: `semanticAssistantAvailable`, `knowledgeSearchAvailable/Checked`,
     `themesAvailable/WorkspaceIndexed`, `imageGenerationAvailable/Checked`,
     `openTerminalSupported`, `platformContextMenuSupported`, `nativeDragOutSupported` (~70 sites;
     `image-wiring.test.ts` builds a fake shell object, so it needs a small test harness change).
  2. Modal request payloads: `*Request` fields (`savePlaylistRequest`, `splitFileRequest`, ...,
     `pendingConflict`, `pendingPermanentDelete`, `closeTabConfirmation`, `contextMenu`).
  3. Find-files (`findFiles*`), checksum/duplicate/comparison state, notes/snapshot/link-doctor
     panel state (each already has its own state object; the work is to hang it off the tree).
  4. Workspace/volumes/connections lists (`workspace`, `volumes`, `connections`,
     `workspaceSummaries`, `systemLocations`).
  5. Replace getter walls (`getX: () => shellState.x`) with `state()` plus `update`, controller by
     controller, once its fields are in the tree. Not started: slice 1 only changed the shell's
     own reads, so the getter lambdas still exist but now read the tree.
- `createShellState` does not initialise `appState`; `setOverlay` is a no-op before `oninit`
  creates the tree. The first view runs after that, so no user action is lost, but a test that
  builds a bare `ShellState` must create the tree first.
