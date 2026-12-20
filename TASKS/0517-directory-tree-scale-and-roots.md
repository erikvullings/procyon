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

## Agent Notes
- 2026-12-20 claude: drafted from the directory-tree review. Confirm the virtualisation gap in the
  browser before starting.
