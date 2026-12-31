# 0563 Copying many small files takes 6.9 times as long as `cp -R`

Status: done
Priority: high
Subsystem: backend, operations
Depends on: none

## Context
`docs/benchmarks.md` (task 0440): 10,000 small local files (in 100 folders) take 28.2 s through the operation engine
and 4.1 s with `cp -R`, about 2.8 ms against 0.4 ms per file, on an M4 Max with APFS.

## Acceptance Criteria
- The `copy 10000 small files` scenario of `scripts/benchmark-host.mjs` is within 2 times the native
  copy on macOS, with conflict handling, journal, metadata and progress unchanged in behaviour.

## Implementation Notes
- Profile before changing anything (per-file journal writes, `fsync`, stat calls, progress events,
  one-at-a-time execution are candidates, none confirmed).

## Agent Notes
- 2026-12-31 claude: **done: 28.2 s -> 5.9 s** (`cp -R` 4.1-5.9 s on the same machine).
  - Cause (from `sample`): Microsoft Defender's endpoint extension scans a new or cloned file on its
    first `open` (about 0.7-1 ms; `stat` and `utime` by path cost almost nothing). Each copy was
    cloned, then reopened to set metadata the clone already had, then read again for undo evidence.
  - `fm-vfs-local`: `carry::already_carried` decides from paths alone that a clone holds everything
    (mode, times, flags, extended attributes, no ACL of the source's own); commit and carry then
    never open the copy.
  - `fm-operations`: `OperationExecutor::parallel_item`; `scheduler/parallel.rs` runs up to 4 such
    items at once. A conflict or error hands the item back to run alone, after `cleanup_partial`.
    `CopyExecutor` opts in for local, unverified files of at most 4 MiB below a copied root.
  - Undo evidence of a local copy whose size and time still match its source hashes the source.
  - Not measured on Linux or Windows; the gain without a virus scanner is unmeasured.
