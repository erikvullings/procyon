# 0443 Copy engine: small-file parallelism, speed cap, keep awake, Dock/taskbar progress

Status: open
Priority: medium
Subsystem: backend
Depends on: 0303

## Context
Competitors (reviewed 2026-12-09) copy many small files several at a time (rustyfiles:
10,000 small files in 1.0 s, as fast as `robocopy /MT:16`), offer a speed cap, keep the
computer awake during transfers, and show progress on the taskbar. Procyon's engine is the
strongest of the four on durability (journal, recovery, retry, verification, S3 multipart
resume) but copies one file at a time and has none of the above.

## Acceptance Criteria
- Small files (below a size threshold) between local or same-provider locations are copied with
  bounded parallelism; large files stay sequential per device. The journal, conflict policy,
  cancellation and resume behave exactly as today (existing tests unchanged).
- An optional per-operation and global speed cap (bytes per second), changeable while running.
- While any transfer runs the system does not sleep (macOS `IOPMAssertionCreateWithName`,
  Windows `SetThreadExecutionState`, Linux `org.freedesktop.login1` inhibit); released when
  the queue is idle. Opt-out in settings.
- Progress on the Dock icon (macOS) and taskbar button (Windows), with paused and error states.
- Benchmarked in 0440 before and after.

## Implementation Notes
- Parallelism lives in the operation engine (`fm-operations`), not the frontend; same-device
  detection already exists for the disk-space guard (0272).
- Keep-awake and progress are platform adapter capabilities with browser no-ops (spec rule 9).

## Agent Notes
- Parallel writes to one HDD are slower; detect rotational media where the OS reports it, or
  keep the default conservative.
