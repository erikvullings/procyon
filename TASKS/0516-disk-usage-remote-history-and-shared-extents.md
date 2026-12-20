# 0516 Disk usage: remote locations, history, shared extents

Status: open
Priority: medium
Subsystem: backend, frontend, disk-usage
Depends on: none

## Context
Disk usage (0118, 0230–0234) is fast and thorough for local disks: parallel scan, hard links counted
once, cloud placeholders not downloaded, cushion treemap, cleanup candidates. Gaps:
- **Local only.** `disk_usage.rs` rejects any provider other than `local`. Yet OneDrive returns a
  folder's total size directly (Graph `size` on folders), S3 sizes come from a prefix listing, and
  SFTP can use `du` (0506) or a listing.
- **No history.** Each scan stands alone, so "what grew since last month" needs two scans and
  memory. Scans are not saved.
- **Shared extents.** APFS clones and Btrfs/XFS reflinks share blocks; the scan counts each copy at
  full size, so cloned folders look like they use disk space that deleting them would not free.
- 0308 (cleanup report) is still open and builds on this.

## Acceptance Criteria
- Disk usage works on OneDrive (folder sizes from Graph, drilling down on demand), S3 (prefix sums
  with a listing budget and progress) and SFTP (`du -k --max-depth` when allowed, else listing),
  through a provider capability so other providers can join.
- A scan can be saved (compact flat array from 0233, compressed) with time and root. "Compare with
  saved scan" shows growth and shrinkage per folder, sorted by change, in the tree and the treemap.
- On APFS and Btrfs, report "possibly shared" bytes for files with clones (APFS: `ATTR_CMNEXT_PRIVATESIZE`
  where available; Btrfs: `FIEMAP` shared flag), and show "space freed if deleted" separately from
  logical size.
- Tests: OneDrive fixture sizes, saved-scan round trip and diff, shared-extent reporting on a cloned
  file (macOS CI).

## Agent Notes
- 2026-12-20 claude: drafted from the disk-usage review.
