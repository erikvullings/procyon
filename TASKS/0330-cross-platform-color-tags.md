# 0330 Cross-platform color tags with tag virtual folders

Status: done
Priority: medium
Subsystem: backend, frontend
Depends on: 0136, 0162

## Context
Finder tags (0136) are macOS-only: they live in the `kMDItemFinderComment`/`com.apple.metadata:_kMDItemUserTags` xattrs, and Windows/Linux report the capability `false`. There is no cross-platform color label. Requested by the user, who especially wants tags to act as **virtual folders**: a tag view that groups files from any directory, the way smart folders (0162) and basket (0238) already do.

Scope is a Procyon-owned tag store, not file xattrs, so tags work identically on macOS, Windows, Linux and remote/archive locations where xattrs are unavailable.

## Acceptance Criteria
- Tag any file or folder with one of a fixed color palette (and optionally a name) from the context menu, Properties, and the command palette.
- Tags persist in a Procyon-owned store (SQLite or versioned JSON, per the settings/operation-history pattern) keyed by stable entry identity, and survive restarts.
- Sidebar lists tags; selecting one opens a virtual folder listing every tagged entry across directories, with source location shown.
- Tag virtual folders are workspace-restorable like smart folders (0162) and do not snapshot entry arrays.
- Removing or moving a file updates or clears its tag; missing entries show as unavailable, not errors.
- Behaves the same in browser and Tauri hosts (preserve parity).
- Interaction with 0136/0145: when macOS Finder tags exist, decide and document whether they are imported, mirrored, or kept separate. Default: kept separate, no silent writes to xattrs.

## Implementation Notes
- Reuse the virtual-folder plumbing from 0162 and 0238 rather than a new listing path.
- Stable identity: check how 0162 and 0238 key entries before choosing the key (path alone breaks on moves).
- Consider exposing tags as a multi-rename input (0267 already reads tag fields).

## Agent Notes
- Done. Not verified in the Tauri app (the command wiring compiles and mirrors the HTTP routes).
- **Store**: `fm-application/src/file_tags.rs`, versioned JSON `file-tags.json` in the settings directory, atomic writes, bounded (100 000 tagged entries). Key = provider id + URI, the same identity smart folders and the basket use (there is no stable file id across providers). An unreadable or newer-version file is renamed `.unreadable` and the store starts empty.
- **Named tags**: the user creates tags `{id (uuid), name, color}`; color is one of seven palette colours (red, orange, yellow, green, blue, purple, gray). Names are unique ignoring case, max 40 chars; max 200 tags. Entries reference tag ids (store schema v2). API: `GET /tags` (tags + counts), `POST /tags` (create), `POST /tags/update`, `POST /tags/delete` (removes the tag from every entry), `POST /tags/entries`, `POST /tags/assign` (by `tagId`). Tauri commands mirror them.
- **Follows moves**: `ApplicationOperationObserver` calls `follow_operation` on terminal operation states. Completed Move/Rename carry tags to the new location using the undo plan's original→new pairs; Delete/Trash drop them; copies and failed or cancelled operations change nothing. Edits made outside Procyon are not noticed: such an entry shows as unavailable.
- **Virtual folder**: `SearchMode::Tag` (domain + DTO, `query.tags` = tag ids, all must match). `start_tag_search` inspects every tagged location through its provider and registers the list with `search.start_materialized`, so it is a normal `search://` result that restores with the workspace like a smart folder and never snapshots entries. A location that no longer resolves stays listed as a placeholder with `iconKey: "unavailable"` instead of an error. Source location is shown by the search-result row as for any search.
- **API**: `POST /api/v1/tags/colors`, `POST /api/v1/tags/assign`, `GET /api/v1/tags`, `POST /api/v1/tags/rename` and the matching Tauri commands. Locations must be inside the accessible roots (server). At most 5000 entries per call.
- **UI**: core action `core.editColorTags` ("Color Tags…", multi-selection; context menu and command palette, separated from neighbouring groups with Edit Tags and Edit Comment) opens a tag manager: every tag is listed (tri-state toggle on the selection: all / some / none), with edit (name + colour), delete (confirm) and a create row. Dots next to the name use the tag colour; hovering them shows the tag names. The favourites menu lists the named tags with counts and opens the tag folder. Properties has a "Color tags" button.
- **Finder tags (0136/0145)**: kept separate. Procyon tags never write xattrs and Finder tags are never imported or mirrored; both kinds of dot show on a row.
- Known gaps: grid view shows no dots; the open tag folder is not refreshed automatically after tag edits (use Refresh); no multi-rename input.
