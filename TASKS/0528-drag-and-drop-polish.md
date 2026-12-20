# 0528 Drag and drop: spring-loaded folders, auto-scroll, more targets, text and links

Status: open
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
