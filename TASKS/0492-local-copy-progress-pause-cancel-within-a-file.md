# 0492 Local copies: progress, pause and cancel inside a file

Status: open
Priority: high
Subsystem: backend, operations, platform
Depends on: none

## Context
Every local → local copy takes `TransferStrategy::ServerSideCopy`, because both sides share the
`local` endpoint. `LocalFileSystemProvider::server_side_copy` then calls `tokio::fs::copy` (and on
macOS first spawns a `cp -c` process for files ≥ 1 MiB). On that path `copy_item.rs` reports no
bytes (`report_bytes` is only called in the streaming loop), and `tokio::fs::copy` cannot be paused
or cancelled. Copying a 40 GB video to a USB disk shows 0 % until the file is done, and Cancel or
Pause waits for the whole file. Also:
- `cp -c` costs a process spawn per file, and is redundant: `std::fs::copy` already tries
  `fclonefileat` on macOS, `copy_file_range` (reflink on Btrfs/XFS) on Linux and `CopyFileExW` on
  Windows.
- A read-only source is pushed to the slow 128 KiB streaming path (`permissions().readonly()`).

## Acceptance Criteria
- Same-volume copies on a clone-capable filesystem (APFS, Btrfs, XFS, ReFS) clone the file in one
  call and report its full size at once. No subprocess.
- Other local copies run in a cancellable loop with progress: `copy_file_range` in chunks on Linux,
  `CopyFileExW` with a progress routine and cancel flag on Windows, `fcopyfile` with a progress
  callback (or a chunked read/write with large buffers) on macOS. Progress at least every 250 ms,
  pause and cancel within a chunk.
- A read-only source copies through the fast path; the copy's permissions are applied at publish,
  as for other copies.
- Sparse files stay sparse where the filesystem supports it (`SEEK_DATA`/`SEEK_HOLE`).
- Tests: cancelling a 1 GiB local copy stops within a second and leaves no partial at the
  destination; progress events arrive during the copy; a clone is used on APFS (macOS CI).
- Benchmark against Finder/Explorer/`cp` in 0440 for one large file and 10 000 small files.

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review. 0443 (parallel small files) builds
  on this.
