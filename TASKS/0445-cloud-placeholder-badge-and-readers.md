# 0445 Cloud placeholder badge, download action and remaining background readers

Status: open
Priority: medium
Subsystem: cross-cutting
Depends on: 0444

## Context
Task 0444 stopped thumbnails and semantic indexing from downloading cloud placeholders. Users
still cannot see which files are only in the cloud, and a few other readers can run without an
explicit request.

## Acceptance Criteria
- `EntrySummary` carries an availability (`local` / `onlineOnly`) from listings, set by the
  local provider from the attributes it already reads; DTO, OpenAPI and client regenerated.
- The file list shows a cloud badge for online-only entries, with a tooltip; the Photos/grid
  view shows the icon instead of a thumbnail.
- Actions "Download now" and "Free up space" (macOS `NSFileManager`
  `startDownloadingUbiquitousItem` / `evictUbiquitousItem`; Windows `CfHydratePlaceholder` /
  `CfDehydratePlaceholder`) where the platform supports them; hidden elsewhere.
- Audit and gate the remaining readers that can run in bulk: map pins (`read_image_gps`),
  metadata columns and tokens (`files/metadata_tokens.rs`), duplicate and music-duplicate
  scans, checksum panels, disk-usage, directory comparison by content. Each either skips
  placeholders or asks before downloading, with a count.

## Agent Notes
- Directory listings themselves are safe; only content reads download.
