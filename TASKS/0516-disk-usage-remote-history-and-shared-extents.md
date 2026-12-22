# 0516 Disk usage: remote locations, history, shared extents

Status: done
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
- 2026-12-21 claude: **remote scan by listing done; the rest open.** Status in-progress.
  - New `disk_usage_remote.rs`: any non-local provider is walked through `list` (1000-entry
    pages, depth 12, response kept to 5 levels, over-wide folders aggregated like the local scan),
    summing file sizes; physical = logical. Listing budget 20 000 (constant
    `DEFAULT_LISTING_BUDGET`): folders beyond it appear as collapsed, 0-byte nodes and count as
    unreadable (reason `ioError`, since there is no budget reason in the DTO yet), never as empty.
    Progress events every 500 ms; cancellation per listing; an unlistable root is an error, a
    deeper folder is skipped and counted. The local fast path is untouched.
    `DiskUsageCoordinator::new` now takes the provider registry. The frontend never gated the scan
    to local locations, so remote tabs reach it already.
  - Tests (local provider as the listing source): totals sum at every level; a budget of 1 reports
    two unread folders and no children; cancel; missing root errors.
  - **Not done:** the `FOLDER_SIZES` capability and `folder_size_hint` (OneDrive's Graph folder
    `size` is not exposed in the entry summary yet); S3 flat prefix listing; SFTP `du` (waits on
    0506 sign-off); the budget as a setting; a budget reason in the DTO; parallel listing (this walk
    is sequential); tests against the OneDrive/S3/SFTP fixtures; saved scans and compare (check
    0268 snapshot format first); shared extents (APFS/Btrfs); cleanup candidates and trash
    for remote scans; any frontend change.
- 2026-12-22 claude: **provider size hints used by the remote scan.** Status in-progress.
  - The existing `FileSystemProvider::folder_size` hook (SFTP `du`, 0506) is now used by
    `disk_usage_remote.rs`: a folder the response would collapse anyway (deeper than 5 levels) or
    one the listing budget cannot afford is sized by the provider and shown as a collapsed node
    with its real total, not as unread. Providers without a hint behave as before. Test:
    `folders_the_budget_cannot_afford_use_the_providers_own_size` (stub provider).
  - **Still open:** OneDrive Graph folder `size` (not exposed in the entry summary; needs a
    `folder_size` impl in `fm-vfs-onedrive`); S3 flat prefix listing; budget as a setting and a
    budget reason in the DTO; saved scans and compare (frontend + DTO + storage; check 0268's
    snapshot format first); shared extents. **Blocked, not just unfinished:** APFS
    `ATTR_CMNEXT_PRIVATESIZE` and Btrfs `FIEMAP` need `getattrlist`/`ioctl` FFI, which the
    workspace's `forbid(unsafe_code)` rules out without a safe wrapper crate.
- 2026-12-22 claude: **OneDrive and S3 folder sizes, budget setting and reason.** Status in-progress.
  - `fm-vfs-onedrive`: `folder_size` reads the folder item's Graph `size` (one request); the
    fixture now reports a folder's recursive size on a single-item GET. Test counts requests.
  - `fm-vfs-s3`: `folder_size` sums flat `ListObjectsV2` pages (1000 objects each, at most 200
    pages, then `None` so the walk takes over with its own budget). Test on the S3 fixture.
  - Budget is the `remoteScanListingBudget` setting (default 20 000, Settings -> Files area next
    to thumbnails), passed from `FileManagerService::scan_disk_usage` into the remote walk.
    Unlisted folders now carry the new `scanLimit` reason (DTO, event payload, 8 locales)
    instead of `ioError`.
  - **Still open:** saved scans and compare (needs DTO, storage and frontend; 0268's snapshot
    format is not checked yet); cleanup candidates for remote scans; parallel listing.
    **Blocked:** shared extents (APFS `getattrlist`, Btrfs `FIEMAP` need `unsafe` FFI, which the
    workspace forbids).
- 2026-12-22 claude: **the remaining parts.** Status done.
  - Shared extents. The earlier "blocked" note was wrong: the workspace lint is
    `unsafe_code = "deny"`, not `forbid`, and the owner allowed `unsafe` here. macOS asks the
    existing `getattrlistbulk` listing for `ATTR_CMNEXT_PRIVATESIZE` and the data fork's
    allocation; Linux reads `FIEMAP` (`fm-vfs-local/src/shared_extents.rs`) on Btrfs and XFS
    only. `sharedBytes` per node, `sharedExtentsMeasured` per scan; the view shows "Deleting frees
    at least X" (a lower bound: files that only share with each other inside one folder are not
    netted out) or "unknown". APFS is tested with `cp -c`; **the FIEMAP ioctl has not run against
    a real Btrfs or XFS volume** (parsing and mount detection are unit-tested; it cross-compiles).
    Cost on macOS: listing 20 000 cached files went from about 30 ms to 100 ms.
  - Saved scans: `disk_usage_saved.rs`, gzip files under `<settings>/disk-usage-scans`. 0268's
    snapshot format was not reused (per-file, with checksums; a usage tree is depth-capped).
    Save, list, delete and compare endpoints and Tauri commands; the coordinator keeps the last 4
    results. Compare colours the treemap by growth and sorts the list by change, removed entries
    included. Folders either scan did not open are compared as a whole.
  - Remote scans list up to 8 folders at once, suggest clean-up candidates, and offer "Move to
    Trash" where the provider has one (local, OneDrive).
