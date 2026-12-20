# 0530 Accessibility: operation announcements, visual views, screen-reader pass

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the accessibility review.
