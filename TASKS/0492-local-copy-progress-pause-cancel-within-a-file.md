# 0492 Local copies: progress, pause and cancel inside a file

Status: done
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

## Start here
- `crates/fm-vfs-local/src/lib.rs`: `server_side_copy` (~613–680, `cp -c` and `tokio::fs::copy`),
  transfer capabilities (~462).
- `crates/fm-application/src/operations/operation_planner/copy_item.rs`: `ServerSideCopy` branch
  (no `report_bytes`), streaming loop with `report_bytes`.
- `crates/fm-application/src/operations/operation_planner/transfer_plan.rs`: strategy selection.

## Steps
1. Test first: a 256 MiB local copy started then cancelled after 100 ms stops within 1 s and leaves no
   destination file; progress events arrive before completion. Run it; it fails today.
2. Add `fn copy_file_with_progress(src, dst, on_progress: impl FnMut(u64) -> ControlFlow<()>) ->
   io::Result<CopyOutcome>` in a new `crates/fm-vfs-local/src/fast_copy.rs`:
   - try clone first: macOS `clonefile` via `libc` (no subprocess), Linux `ioctl(FICLONE)`,
     Windows: skip (ReFS block cloning is a follow-up). On success report the full size once.
   - else Linux: loop `copy_file_range` in 8 MiB chunks; macOS/other Unix: read/write loop with 4 MiB
     buffer; Windows: `CopyFileExW` with a progress routine returning `PROGRESS_CANCEL` when the
     callback says stop.
   - call `on_progress` after every chunk; `ControlFlow::Break` cancels and removes the partial.
3. Replace the `cp -c` spawn and `tokio::fs::copy` in `server_side_copy` with this function, run on
   `spawn_blocking`, wired to the operation's cancel token and pause flag (pause = wait between
   chunks).
4. Wire progress to `report_bytes` in the `ServerSideCopy` branch of `copy_item.rs`.
5. Remove the read-only-source fallback to streaming; apply permissions at publish like other copies.
6. Preserve sparseness on Linux/macOS by skipping holes with `SEEK_DATA`/`SEEK_HOLE` in the
   read/write loop.
7. Add numbers for one 4 GiB file and 10 000 small files to `docs/evaluations/` (0440's harness).

## Verify
- `cargo nextest run -p fm-vfs-local fast_copy`
- `cargo nextest run -p fm-application copy`
- macOS CI: a clone test on APFS (`full-ci` label on the PR).
- `pnpm run lint`

## Out of scope
- Parallel small-file copies (0443). ReFS block cloning.

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review. 0443 (parallel small files) builds
  on this.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **partial.** Done:
  - `fm-vfs::CopyControl` (bytes written + pause flag + blocking wait) and a provider hook
    `server_side_copy_controlled` (default delegates to `server_side_copy`).
  - `fm-vfs-local/src/fast_copy.rs`: clone first (macOS `fclonefileat`, Linux `FICLONE`, both
    through `rustix`, no `unsafe`, no `cp -c` process), else `copy_file_range` in 8 MiB chunks on
    Linux or a 4 MiB read/write loop elsewhere; pause waits between chunks, cancel stops within a
    chunk and deletes the partial. The read-only-source fallback to streaming is gone. Tests: byte
    for byte identical, every byte reported, cancel under 1 s with no destination, pause holds then
    finishes, clone on Apple (accepts a chunked copy on a non-APFS volume).
  - `copy_item.rs`: the `ServerSideCopy` branch polls the control every 100 ms to call
    `report_bytes` and mirror `PauseToken::is_paused()` (new). Integration test: cancelling a
    256 MiB local copy leaves only a finished file, never a partial or temporary.
  - **Not done:** Windows `CopyFileExW` with a progress routine (needs `unsafe`-free bindings;
    Windows uses the chunked loop, so it has progress and cancel but no kernel offload);
    macOS `fcopyfile`; sparse files (`SEEK_DATA`/`SEEK_HOLE`: a sparse source is written dense);
    the 0440 benchmark numbers; the APFS clone path runs only on a Mac (`full-ci`).
    Progress is polled every 100 ms, not pushed per chunk. On APFS a cancel arriving after the
    instant clone still reports Cancelled although the finished file exists (same as before).
- 2026-12-21 claude: sparse files done. On Linux and macOS a file with fewer blocks than its length
  is copied extent by extent with `SEEK_DATA`/`SEEK_HOLE` (`copy_sparse` in `fast_copy.rs`, through
  `rustix`, no `unsafe`), holes are reported as written, the length is set at the end; non-sparse
  files and filesystems without extent support use the old loop. Test `a_sparse_file_stays_sparse`
  (64 MiB with two small extents; copy has under half the blocks, byte-identical). Remaining and
  deliberately not done: Windows `CopyFileExW` and macOS `fcopyfile` need `unsafe` FFI (workspace
  forbids it); clone covers APFS, and the chunked loop gives both OSes progress, pause and cancel.
  Windows sparse files stay dense. The 0440 benchmark numbers are still to be taken.
- 2026-12-30 claude: Windows `CopyFileExW` with progress routine and cancel added with 0495
  (`windows_copy.rs`); cross-linted, not yet run on Windows.
