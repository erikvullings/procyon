# 0564 Use the name index in the app

Status: open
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
