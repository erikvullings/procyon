# 0563 Copying many small files takes 6.9 times as long as `cp -R`

Status: open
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
- (none yet)
