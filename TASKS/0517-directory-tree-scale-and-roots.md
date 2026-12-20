# 0517 Directory tree: large folders, live updates, all roots

Status: open
Priority: low
Subsystem: frontend, directory-tree
Depends on: none

## Context
The directory tree sidebar (0139) is rooted at the active pane's provider root, supports keyboard
navigation and drag and drop. From reading `directory-tree.ts` and `directory-tree-state.ts`:
- Expanded nodes render all their children; there is no row virtualisation. Expanding a folder with
  thousands of subfolders (`node_modules`, mail stores, photo libraries by day) builds thousands of
  DOM nodes.
- Children are loaded on expand and marked stale, but nothing refreshes an expanded node when its
  folder changes on disk; the panes do get watcher events.
- One root at a time: favourites, volumes, connections and workspaces are not in the tree, so moving
  between them means leaving it.

## Acceptance Criteria
- The tree renders as a flat, virtualised list of visible rows (same approach as the directory
  table); expanding a node with 10 000 children stays smooth (test with the mock generator).
- Expanded nodes subscribe to the same change notifications as the panes and update in place,
  keeping the selection and expansion.
- An optional "all locations" mode: top-level groups for Favourites, Volumes, Connections and
  Archives open in panes, each lazily expandable.
- Expansion state is remembered per root across restarts.
- Tests for virtualisation (rendered row count bounded) and live update on a create/delete event.

## Start here
- `frontend/src/features/directory-tree/directory-tree.ts`, `directory-tree-state.ts`.
- Virtualised list to copy from: the directory table in `frontend/src/features/directory-table/`.
- Change notifications: how panes subscribe to directory deltas (search `delta` in
  `frontend/src/features/panes/`).

## Steps
1. Confirm in the browser (mock runtime, a folder with 10 000 subfolders) how many DOM rows render
   when expanded. Record the count in Agent Notes. If it is already bounded, skip step 2.
2. Flatten visible nodes into an array (depth, node) and render only the rows in the viewport plus
   overscan, reusing the directory table's virtualisation helper.
3. Expanded nodes subscribe to directory deltas for their location; apply adds/removes/renames in
   place, keeping selection and expansion.
4. "All locations" mode (setting): top-level groups Favourites, Volumes, Connections, Open archives,
   each lazily expandable.
5. Persist expanded paths per root in settings; restore at startup.

## Verify
- `pnpm --dir frontend exec vitest run src/features/directory-tree` including a test that the rendered
  row count stays ≤ viewport rows + overscan with 10 000 children.
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the directory-tree review. Confirm the virtualisation gap in the
  browser before starting.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
