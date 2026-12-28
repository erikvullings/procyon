# 0528 Drag and drop: spring-loaded folders, auto-scroll, more targets, text and links

Status: in_progress
Priority: low
Subsystem: frontend, desktop
Depends on: 0062

## Context
0062 covers the core (pane ↔ pane, OS drag in/out, conflict confirmation) and stays in progress
for manual platform checks. Behaviour people expect from Finder and Explorer that is not there:
- **Spring-loaded folders.** Hovering over a folder during a drag does not open it, so a target two
  levels down cannot be reached without dropping first.
- **Auto-scroll.** Dragging near the top or bottom edge of a long list does not scroll it.
- Drop targets limited to rows and panes: tabs, breadcrumb segments, favourites and tree nodes
  should accept drops too (tree nodes partly do).
- Dropping **text or a URL** (from a browser or editor) does nothing; Finder creates a text clipping
  or `.webloc`, and Explorer a `.url`. Dropping an image from a browser could save the image.

## Acceptance Criteria
- Hovering a folder row, tab or breadcrumb for ~700 ms during a drag opens it (configurable, off
  switch); leaving restores the previous location if nothing was dropped.
- Auto-scroll with speed proportional to distance from the edge, in the directory table, grid, tree
  and photos view.
- Tabs, breadcrumb segments and favourites are drop targets with the same validation and
  highlighting as rows.
- Dropping text creates a `.txt` (name from the first line, editable); dropping a URL creates a
  `.url`/`.webloc`/`.desktop` per platform, or downloads it when it points at a file and the person
  holds a modifier. All through the operation engine.
- Unit tests for the target resolution; manual notes per platform as in 0062.

## Start here
- `frontend/src/features/drag-drop/drag-drop.ts`, `pointer-file-drag.ts`.
- Drop targets: directory table rows, tabs, breadcrumbs, favourites, tree (search `onDrop` in
  `frontend/src/features`).

## Steps
1. Spring-loading: while dragging over a folder row, tab or breadcrumb for 700 ms (setting, 0 = off)
   open it in the pane; on drag end without a drop, navigate back.
2. Auto-scroll: when the pointer is within 40 px of a scroll container's edge, scroll by
   `(40 - distance) * 0.6` px per animation frame.
3. Make tabs, breadcrumb segments and favourites drop targets using the same validation function as
   rows.
4. Text drop: `text/plain` → create `<first 40 chars of first line>.txt` via the create-file operation;
   URL drop (`text/uri-list`) → `.webloc` (macOS), `.url` (Windows), `.desktop` (Linux); with Alt held
   and a URL to a file, download it through the engine.

## Verify
- Unit tests for target resolution, spring-load timer and auto-scroll speed function.
- `pnpm --dir frontend exec vitest run src/features/drag-drop`; manual notes per platform; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the drag-and-drop review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: Implemented, test-first for the new pure modules. New: `features/drag-drop/`
  `auto-scroll`, `spring-load`, `drag-assist`, `location-drop` (one rule set for rows, tree, tabs,
  breadcrumbs, favourites), `drop-zone`, `dropped-text`; `workspace/pane-drop-targets`,
  `panes/pane-drop-zones`, `app/drop-wiring`. Setting `springLoadDelayMs` (default 700, 0 = off,
  max 5000). `createFile` gained `sourceUrl` (`operation_planner/download.rs`): http/https only,
  never overwrites, partial file removed on failure/cancel, 4 GiB cap, URL kept out of errors.
  Checked in the mock runtime with synthetic DOM drag events (not a real OS drag): text/link dialog,
  folder spring-load and restore, favourites menu spring-load, tab and breadcrumb drop.
  **Not done / open (why this stays in_progress):**
  - Desktop (Tauri): text and link drops never reach the webview. wry hands every OS drag to
    Tauri's handler, which swallows it and reports file paths only. Needs a native change.
  - Tree nodes and favourite entries do not spring open (not in the acceptance criteria).
  - A download shows no total size, so progress is bytes only.
  - No real-pointer or OS drag was run on any platform.

- 2026-12-28 claude: review fixes. New files (download and plain `createFile`) are written to a
  private temporary and published without overwriting, so zip destinations work and no final name
  is ever removed. Downloads check every redirect hop: `fm-server` reads public addresses only, the
  desktop all but link-local/metadata; no proxy is used. Downloaded local files are marked
  (quarantine / Zone.Identifier). Desktop `over`/`leave` now drive spring-load and auto-scroll.
  S3 and FTP have no atomic no-replace publish: a file created between the check and the rename
  can still be replaced there.

## Manual verification (not run)

On macOS, Windows and Linux desktop, and in a browser host:
1. Drag a selection over a folder row, a tab and a path segment: each opens after ~0.7 s. Press
   Escape or drop outside: the pane returns. Drop inside: it stays. Delay 0: nothing opens.
2. Drag to the top and bottom edge of a long table, grid, tree and photos view: it scrolls, faster
   nearer the edge.
3. Drop onto a tab, a path segment and a favourite (rest on the star to open the menu).
4. Desktop: spring-load into a folder, then drag out of the window: Finder/Explorer receives the
   files originally picked up.
5. Browser host: drag selected text and a link from another tab onto a pane; with Alt/Option on a
   link to a file, it downloads. Open the created `.webloc` / `.url` / `.desktop`.
