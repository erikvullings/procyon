# 0415 One background-scan job registry

Status: done
Priority: medium
Subsystem: backend
Depends on: none

## Context
Link doctor, music duplicates and snapshots (`crates/fm-application/src/files/`) each defined a
near-identical `ScanHandle`/`JobHandle` (`roots`, `CancellationToken`, `Mutex<State>`, `update`)
and repeated start (empty roots rejected with `ROOT_REQUIRED`, `Uuid::new_v4`, insert,
`tokio::spawn`), `handle()`, `cancel()` and `page()` (`limit.clamp(1, 500)` plus offset/has_more
arithmetic). Finished jobs were never removed from the maps, so a long session leaked every result
set.

## Acceptance Criteria
- One generic `JobRegistry<P, S>` owns id allocation, spawning, cancellation, cancel-on-drop,
  retention of finished jobs and offset/limit paging with a progress snapshot
- The three scans use it; their DTOs and public behaviour are unchanged, except that old finished
  jobs are evicted
- Lifecycle, paging and eviction tests are written once against the registry
- The repeated `limit.clamp(1, 500)` of the same concept shares one function

## Implementation Notes
- `files/job_registry.rs`: `JobState` trait (items + `is_finished`), `Job<P, S>` handle,
  `JobRegistry`, `PageWindow`, `require_roots`, `clamp_page_limit`.
- Retention: running jobs are never evicted; when a job starts, the oldest finished jobs beyond
  `MAX_FINISHED_JOBS` (16 per registry) are dropped. Count-based, no clock, deterministic. A paged
  or cancelled-after-eviction id answers `NotFound`. No TTL: a finished scan's memory is bounded
  by the count instead.
- Dropping the registry (service drop) cancels running jobs.
- Disk usage (`disk_usage_coordinator.rs`) was not migrated: its ids are caller-supplied, it is
  scoped to one awaited future rather than a spawned job, it has no pageable results, and it
  needs "cancelled before start" memory. Forcing it in would add options to the registry that no
  other user needs.
- The `clamp(1, 500)` in `checksum_coordinator.rs` and `search_comparison_coordinator.rs` now
  call `clamp_page_limit`; their stores are unrelated.

## Agent Notes
- Done. Registry tests: paging with has_more and beyond-end offset, limit clamp, unknown ids,
  cancel reaching a running job, params visible to the page builder, eviction of oldest finished,
  running jobs kept, cancel on drop, `require_roots`.
- Behaviour change: finished scans beyond the 16 most recent are no longer pageable. The frontend
  does not need older results once it starts a new scan; not verified in the UI.
