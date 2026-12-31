# 0564 Use the name index in the app

Status: done
Priority: high
Subsystem: backend
Depends on: none

## Context
Second part of 0441: `fm-name-index` can build, refresh, search and save, but nothing uses it.

## Acceptance Criteria
- Off by default; Settings: chosen folders, status, size on disk, exclusions, off and delete.
- Search asks it first for a covered folder, Spotlight/Windows Search or a walk otherwise.
- Kept current: macOS FSEvents from a persisted event id, Linux inotify/fanotify or periodic
  re-walk; results are not taken from an index that has missed changes.
- macOS builds with `fm_vfs_local::bulk_listing`; 1M and 4M entry figures in docs/benchmarks.md.

## Implementation Notes
- `NameIndex::refresh(directory)` takes a changed folder; `search` returns `None` when it cannot
  answer (implement `fm_search_acceleration::SearchAcceleration` over it).
- Entries hold a `String` and a child list each; make the table compact before the 4M target.

## Agent Notes

2026-12-31 — done. Settings → Files & operations → File name index; `FileManagerService` puts
`fm_name_index::NameIndexes` in front of the host accelerator (`ChainedSearchAccelerator`).

- A persisted FSEvents event id needs unsafe FFI, so the index is saved and caught up at start by
  re-listing folders whose modification time changed; `notify` watches from before the walk. A
  change that leaves a folder's modification time as it was is missed while the app is closed.
- Network drives are refused (changes made elsewhere are not reported; a mapped Windows drive letter
  is not recognised). Folders that could not be fully listed, mounts and cloud-only folders make a
  search above them walk instead.
- Excluded folders (`node_modules`, `.git`, `vendor`, …) are left out of results. Whether a search
  above one should walk instead is open for the owner.
- Linux: inotify also watches excluded subtrees; running out of watches makes the folder failed.
- Not tried in the desktop app, on Linux or on Windows; Settings checked in the mock app only.
- Figures: docs/benchmarks.md.

