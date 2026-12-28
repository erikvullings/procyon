# 0530 Accessibility: operation announcements, visual views, screen-reader pass

Status: in_progress
Priority: medium
Subsystem: frontend, accessibility
Depends on: 0066

## Context
The basics are in place: the directory table is an ARIA grid with row indices and selection, many
dialogs and status regions have roles, axe tests run in CI (0066). The manual phase of 0066 (keyboard
and screen readers) is still open, and some parts are not covered:
- **Operations are not announced.** The operation centre has no live region, so a screen-reader user
  does not hear that a copy finished, failed or is waiting for a conflict choice.
- **Visual-only views**: the disk-usage treemap (canvas), the semantic theme map, the photo map and
  the justified photos view have no equivalent a screen reader or keyboard user can work with, or
  it is unclear whether they do.
- Focus return after closing dialogs, the viewer and the lightbox has not been checked everywhere.
- Reduced motion is handled in 14 CSS rules; animations in canvas and JS (treemap zoom, map fly-to,
  slideshow transitions) need the same check.

## Acceptance Criteria
- A polite live region announces operation start (once), completion, failure and conflicts needing
  a decision; assertive only for failures. Rate-limited so bulk operations don't flood it.
- Each visual view has a keyboard-reachable, screen-reader-readable alternative: the treemap
  paired with a keyboard-navigable folder list that stays in sync with it; the theme and photo maps as
  sortable lists; the photo grid as a grid with names and dates.
- Focus returns to the invoking element after every dialog, viewer and lightbox closes (test per
  component).
- `prefers-reduced-motion` respected by JS/canvas animations.
- The manual pass from 0066 done with VoiceOver (macOS), NVDA (Windows) and Orca (Linux) on the
  core flows (browse, select, copy with conflict, rename, search, settings), results recorded in
  `docs/architecture/accessibility.md`.

## Start here
- Operation centre: `frontend/src/features/operations/operation-centre.ts`, `operation-state.ts`.
- Visual views: `frontend/src/features/disk-usage/cushion-treemap.ts`,
  `frontend/src/features/semantic/scatter.ts`, `frontend/src/features/map/map-view.ts`,
  `frontend/src/features/directory-table/photos-layout.ts`.
- 0066's notes and `docs/architecture/accessibility.md` (create if missing).

## Steps
1. Add one app-level live region component (`role="status"`, `aria-live="polite"`) and an
   `announce(text, { assertive })` helper; assertive uses a second region with `role="alert"`.
2. Announce operation start (once per operation), completion, failure, and "decision needed"; at most
   one announcement per 2 s per operation.
3. Treemap: a synced folder list (the tree already exists) — moving focus in the list highlights the
   tile and vice versa. Theme map and photo map: a sortable list view toggle. Photos grid: grid role
   with name and date per cell.
4. Focus return: for each dialog, viewer and lightbox, store `document.activeElement` on open and
   restore on close; add a test per component.
5. `prefers-reduced-motion`: skip treemap zoom animation, map fly-to (jump instead), slideshow
   transitions.
6. Do 0066's manual pass with VoiceOver, NVDA and Orca on: browse, select, copy with conflict, rename,
   search, settings. Record results in `docs/architecture/accessibility.md`.

## Verify
- `pnpm --dir frontend exec vitest run src/features/operations src/features/disk-usage
  src/features/preview`; the existing axe tests pass; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the accessibility review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: steps 1-5 implemented and tested; coverage and limits in
  `docs/architecture/accessibility.md`. Open: step 6, the manual VoiceOver/NVDA/Orca pass (needs a
  person). Not done until that is recorded.
