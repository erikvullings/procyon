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

## Start here
- `crates/fm-application/src/files/disk_usage.rs` (rejects non-local providers ~717).
- `frontend/src/features/disk-usage/disk-usage-view.ts`, `cushion-treemap.ts`.
- Provider listing APIs: `crates/fm-vfs-onedrive/src/provider.rs`, `fm-vfs-s3`, `fm-vfs-sftp`.

## Steps
1. Add a provider capability `FOLDER_SIZES` and a trait method `folder_size_hint(location) ->
   Option<u64>` (OneDrive: Graph `size` on folders).
2. Remote scan: for providers without hints, walk with listing under a request budget (setting,
   default 20 000 listings) with progress; S3 lists the prefix flat (no delimiter) and sums sizes.
   SFTP uses `du` from 0506 when allowed.
3. Remove the local-only rejection; keep the local fast path unchanged.
4. Saved scans: check first whether 0268's snapshot format (`docs/architecture/snapshot-format.md`)
   and its compare can be reused; if so, use them. Otherwise "Save scan" writes the flat array (0233 format) compressed with zstd to the app data
   folder with root and time; "Compare with saved scan" computes per-folder deltas; the tree and
   treemap colour by growth.
5. Shared extents: macOS — get private size per file where `getattrlist` offers
   `ATTR_CMNEXT_PRIVATESIZE`; Linux Btrfs/XFS — `FIEMAP` with `FIEMAP_EXTENT_SHARED`. Show "space
   freed if deleted" next to logical size; "unknown" where not available.

## Verify
- Tests: OneDrive fixture sizes; saved scan round trip; delta computation; shared-extent test on APFS
  in macOS CI.
- `cargo nextest run -p fm-application disk_usage`; `pnpm --dir frontend exec vitest run
  src/features/disk-usage`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the disk-usage review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
