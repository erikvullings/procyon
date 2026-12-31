# 0441 Own whole-disk name index

Status: open
Priority: high
Subsystem: backend
Depends on: 0166

## Context
Native indexed search (task 0166) asks Spotlight (macOS) and Windows Search. Both skip folders
they do not index (developer trees, excluded volumes, external drives, many Windows paths), so
name search silently misses files. Arke reads the NTFS Master File Table and follows the USN
journal; rustyfiles watches folders and re-lists only changed ones. Both answer as you type.

## Acceptance Criteria
- An optional name index covers chosen local volumes: names, parent links, size, modified time,
  kind. No file contents.
- Windows: built from the NTFS MFT, kept current from the USN journal, resumed from the last
  journal position after a restart. Needs only the access the user already has, or runs in an
  optional service the user installs, with the trade-off shown.
- macOS: built by a bulk walk (`getattrlistbulk`, already in `fm-vfs-local::bulk_listing`),
  kept current from FSEvents with its event id persisted for resume.
- Linux: bulk walk plus fanotify/inotify where available; otherwise periodic re-walk.
- Search uses this index first and Spotlight/Windows Search as a fallback; results honour the
  same exclusions as semantic indexing (caches, `node_modules`, `.git`).
- Index status, size and exclusions in Settings; the index can be turned off and deleted.
- Benchmarked in 0440: build time and memory for 1M and 4M entries, query latency.

## Implementation Notes
- Store: a compact on-disk table (sorted names + parent ids), memory-mapped; no database
  server.
- Keep it behind the existing search acceleration seam (`fm-search-acceleration`) so the
  query side does not change.

## Agent Notes
- Reading the MFT directly normally needs administrator rights; Arke solves this with an
  optional background service. Decide before coding; do not prompt for elevation at startup.
- 2026-12-31 claude: owner chose an optional background service, as Arke does it. Arke
  (Koimsurai/Arke) is AGPL-3.0, Procyon MIT: take the design, copy no code.
  First slice: `crates/fm-name-index` (build, per-folder refresh, substring search, save/load;
  std only, no mmap, no `unsafe`). Not wired into the app. On `~/dev`, 656k entries: build 21 s
  (plain `read_dir` + stat), 27.9 MB saved (~42 B/entry), load 45 ms, search 42 ms. The acceptance
  list's 1M/4M runs are not done. Rest split into 0564 (app, following changes) and 0565 (Windows
  MFT/USN service).
- 2026-12-31 claude: 0564 (app use) done in `b8a40e54`; 0565 (Windows NTFS service) blocked on
  Windows testing (`ca64ebec`). Still open here: the 1M and 4M entry acceptance runs; not done.
