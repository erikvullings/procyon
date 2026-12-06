# 0313 More compelling timeline / date view

Status: in_progress
Priority: medium
Subsystem: frontend
Depends on: 0134

## Context
Task 0134's "photo app mode" already groups grid tiles into **same-day runs** via
`photo-grouping.ts` (`groupEntriesByDay` / `layoutPhotoLines`), keyed on `modifiedAt`. It works but
is limited: it only buckets by *day*, the runs are contiguous-in-current-sort-order (so any non
date-descending sort legitimately splits a single day into several runs), and it's a grid overlay
rather than a real *timeline* you navigate. Users browsing photo/document archives want to jump by
week/month/year and move through time, not just see day headers above a tile grid.

This is an enhancement to 0134's grouping, not a new subsystem — it reuses the date bucketing and
the virtualized grid.

## Acceptance Criteria
- **Granularity toggle**: group by day / week / month / year, selectable (persisted per tab, 0030);
  buckets are computed from the entry date regardless of the active sort, so a month is one bucket
  even if the pane is sorted by name.
- **Choose the date axis**: `modifiedAt` by default, with an opt-in switch to the photo EXIF
  "date taken" (when available) / `createdAt` so a camera roll groups by when a shot was made, not
  when it landed on disk.
- **Navigation**: a lightweight way to jump within the timeline — scroll-to-next-bucket control and
  a minimap/calendar-strip (month grid) that highlights the current bucket and jumps on click.
- **Virtualized**: the timeline is windowed like the rest of the grid (0024) — grouping a large
  folder produces one header per occupied bucket, not per calendar unit, and rendering stays bounded.
- **Photo-mode parity**: works in both grid and any future list presentation; keyboard-accessible
  (0066); both browser and Tauri hosts behave identically.

## Implementation Notes
- Extend `groupEntriesByDay` into a general `bucketEntriesByDate(entries, granularity, axis)` that
  returns stable bucket keys; keep `layoutPhotoLines`'s header/row `GridLine` shape so the grid
  renderer barely changes.
- EXIF date extraction should reuse the existing image-metadata path (0273) rather than add a new
  parser; fall back to `modifiedAt` when no EXIF date is present.
- The calendar-strip minimap is presentational and can be a small standalone component; it only needs
  the set of occupied bucket keys and the current one.
- Don't remove today's day-grouping behaviour — the granularity toggle is additive, with "day" as
  the current default so nothing regresses for existing photo-mode users.

## Agent Notes
- 2026-12-06 claude: Built and checked in the mock runtime (grid, photo mode on). Done:
  - `bucketEntriesByDate(entries, granularity, axis)` in `photo-grouping.ts`: day / week (keyed by
    its Monday) / month / year, newest first, "unknown" last, independent of the pane's sort; one
    bucket per occupied period. `layoutPhotoLines` now emits rows as explicit `indices` (a bucket's
    entries need not be contiguous in the pane order) and headers with a `key`. This also merges a
    day that a non-date sort used to split into several runs; the old contiguous-run behaviour is
    gone on purpose, since the task asks for buckets regardless of sort.
  - Date axis: `modified` (default) or `created`.
  - Timeline bar in `directory-grid.ts` (photo mode only): granularity and date buttons
    (`aria-pressed`), previous/next bucket, and one chip per occupied bucket that jumps there and
    marks the current one (`aria-current`). The grid stays virtualized: it windows over header and
    row lines. i18n x8 (`photoGrouping.*`). Choice kept per tab in `pane.ts` `timelineByTab`.
  - Tests: photo-grouping.test.ts (rewritten for the new contract), 4 grid tests for the bar.
  Not done, so the task stays `in_progress`:
  - EXIF "date taken" axis: `EntrySummary` carries no EXIF date; it needs the image-metadata path
    (0273) per entry, which is an async fetch per tile. Left out rather than faked.
  - Persistence: the choice lives in the pane like photo mode itself, so it is per tab but not
    saved across restarts (0030 persists neither).
  - The strip is a row of chips, not a month grid/calendar.
  - Keyboard: tile cursor moves in the pane's order. When the pane is date-sorted (the common
    case) that matches the bucket layout; under another sort, arrow keys can jump between
    buckets. The bar's buttons are focusable and labelled.
  - Not checked: Tauri host, or the bar against real dated photos (mock entries have no dates).
- 2026-12-06 claude (follow-up): done since the entry above:
  - EXIF axis: `TimelineAxis` gained `taken`. `timestampOf(entry, axis, takenAt)` reads the capture
    time as UTC (it has no zone, so the camera's own day stays the day shown) and falls back to
    `modifiedAt`. The grid fills `takenAt` lazily from the existing `ImageSummaryLoader` (0347/0273,
    `ImageSummary.takenAt`), keeping results in `takenByKey` so a folder larger than the loader's
    5000-entry cache is not re-read on every render. Tiles move into place as batches arrive.
  - Calendar strip: `timeline-calendar.ts`, a Monday-first month grid. Days with entries are buttons
    that jump to their bucket at the active granularity; the current bucket's days carry
    `aria-current`; paging months is local state that resets on pick. Toggle button "Calendar" in
    the bar.
  - Keyboard: `timelineOrder` + `displayStepOffset` map arrow/page/Home/End to the next tile on
    screen (`photoDisplayMove` in `pane.ts`); identity when the pane is date-sorted newest first.
    Type-to-select is unchanged.
  - Tests: photo-grouping (taken, order, calendar helpers), timeline-calendar, 2 grid tests, 2 pane
    tests. i18n x8 (`axis_taken`, `calendar`, `previousMonth`, `nextMonth`).
  Still open (task stays `in_progress`):
  - Persistence across restarts (needs a settings slice; 0030 persists neither photo mode nor this).
  - Not run in Tauri or against real camera photos; the `taken` axis was only tested with fakes.
  - `taken` shows the fallback day until a file's summary has loaded; there is no loading indicator.
  - The keyboard remap uses the loader's cache, so with more than 5000 photos an evicted summary can
    briefly order a tile differently from the grid's own `takenByKey`.
