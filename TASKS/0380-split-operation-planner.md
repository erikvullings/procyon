# 0380 Split operation_planner into planning, conflict and execution submodules

Status: done
Priority: medium
Subsystem: backend, operations
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. `crates/fm-application/src/operation_planner.rs` is 6,823 lines (4.3k
code) with only 8 public fns and 24 `Mutex`/`RwLock` uses: a deep module (good interface) whose
implementation is now hard to navigate. Tests already live under `operation_planner/tests`.

## Acceptance Criteria
- `operation_planner.rs` becomes a small `mod.rs`-style front with submodules (e.g. `plan`, `conflicts`, `execution`, `progress`), none above ~1.2k lines
- Public interface unchanged; lock ownership documented per submodule
- All operation tests green, including Windows CI

## Implementation Notes
- Read ADR 0005 (scheduler and conflict handling) first.

## Agent Notes
- Created from the 2026-12-05 review.
- 2026-12-05 done. `operation_planner.rs` is now a ~55-line front (module table, lock policy,
  `pub(crate)` re-exports: `OperationPlanner`, `FilingGuard`, `fingerprint`, `copy_name`,
  `conflict_error`, `effective_resolution`), so no caller changed. Submodules under
  `operation_planner/`: `plan` (609), `transfer_plan`, `create_rename`, `copy`, `copy_item` (746,
  largest), `copy_compare`, `capacity`, `moves`, `group`, `delete`, `archive`, `undo`,
  `fingerprint`, `conflicts`, `errors`. Each executor struct lives with its impls; cross-module
  items/fields are `pub(super)`. Each module header names the locks it owns; guards never span an
  `.await` (async_trait futures are `Send`).
- Tests moved verbatim out of the inline `mod tests` into `operation_planner/tests.rs` (shared
  fixtures) + `tests/{planning,providers,cancellation,capacity,sized_writes,resume,verification,
  journaling}.rs` (largest `providers`, 822); `tests/live.rs` unchanged. Same 42 tests.
- Verified: `cargo nextest run -p fm-application` 1745/1745, clippy `-D warnings` and fmt clean,
  rustdoc private-items links clean. No path literals changed, but Windows CI not run locally.
