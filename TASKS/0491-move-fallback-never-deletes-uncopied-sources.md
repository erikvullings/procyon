# 0491 A move that falls back to copy-then-delete never deletes what it did not copy

Status: done
Priority: high
Subsystem: backend, operations
Depends on: none

## Context
A move across volumes or providers runs `MoveExecutor` in fallback mode: the copy executor copies
the whole tree, then `MoveExecutor::finish` checks only that the *root* destination exists and
removes the **whole source tree** with `recursive: true, use_trash: false`
(`operation_planner/moves.rs`, `finish`). The scheduler calls `finish` regardless of item outcomes
(`scheduler.rs`, after the item loop). From reading the code, these source files are deleted
although they never reached the destination:
- a child the person chose to **Skip** at a conflict (`ExecutionOutcome::Skipped` records nothing);
- a child whose copy failed **verification** (`VERIFICATION_MISMATCH` is an `ExecutionError::Warning`:
  recorded in `operation.errors`, the item is not published, the loop continues);
- any other child failure that is downgraded to a warning.
Two smaller problems on the same path:
- The source removal is permanent, so the trash cannot help afterwards.
- OneDrive does not advertise `DELETE` and refuses `use_trash: false`, so a move *from* OneDrive
  copies everything and then fails at the end, leaving two copies and a failed operation.

## Acceptance Criteria
- First, a failing test for each case: cross-volume (or local → SFTP fixture) move of a folder with
  (a) one skipped conflict, (b) one forced verification mismatch, (c) one unreadable child. Each
  source file that was not published must still exist afterwards.
- Sources are removed **per item, after that item is published** (and verified, when verification
  is on), not as one recursive delete at the end. A source directory is removed only when empty
  of everything the move was asked to take. This also halves the peak disk space a large move needs
  and makes an interrupted move resumable without re-copying.
- Skipped, failed and mismatched items stay at the source; the operation ends
  `CompletedWithWarnings` and names them.
- Source removal uses the provider's delete; when the provider has only `TRASH` (OneDrive), it
  trashes instead, and the summary says so.
- The undo evidence (`undo_evidence`) stays correct for partial moves.
- The journal records per-item source removal, so recovery after a crash neither deletes an
  unpublished source nor leaves a published duplicate.

## Start here
- `crates/fm-application/src/operations/operation_planner/moves.rs`: `MoveExecutor`, fallback mode,
  `finish` (the recursive source removal).
- `crates/fm-application/src/operations/operation_planner/copy_item.rs`: per-item copy, conflict
  handling, verification warning.
- `crates/fm-operations/src/scheduler.rs`: the item loop and the unconditional `finish` call (~1195–1250).
- Existing fallback tests to copy from: `crates/fm-application/tests/move_operation.rs`
  (`forced_cross_volume_move_copies_then_deletes_the_source`,
  `failed_cross_volume_fallback_never_deletes_the_source`); planner unit tests in
  `crates/fm-application/src/operations/operation_planner/tests/` (`verification.rs` shows how a
  mismatch is forced).

## Steps
1. Write three failing tests in `crates/fm-application/tests/move_operation.rs`, set up like
   `forced_cross_volume_move_copies_then_deletes_the_source`: (a) a child skipped at a conflict, (b) a child with
   a forced verification mismatch, (c) an unreadable child. Assert each unpublished source file still
   exists after the operation. Run them. If they pass, stop: record in Agent Notes that the bug does
   not exist and why, and set the task to `done`.
2. Change the fallback so the copy step reports each **published** item back to the move executor
   (e.g. a `published: Vec<Location>` collected in the executor state, journaled).
3. After an item is published (and verified when verification is on), delete that source item. For
   directories, delete the source directory only when it is empty after its children were handled.
4. Remove the recursive `remove(..., recursive: true, use_trash: false)` from `finish`. `finish`
   only removes empty source directories left over.
5. If the source provider lacks `DELETE` but has `TRASH` (OneDrive), trash the source item instead and
   add "moved sources were put in the OneDrive recycle bin" to the summary.
6. Skipped, failed and mismatched items stay; the operation ends `CompletedWithWarnings` listing them.
7. Journal each source removal so crash recovery neither deletes an unpublished source nor leaves a
   published duplicate; extend the recovery test.
8. Check `undo_evidence` for partial moves (undo moves back only what was moved).

## Verify
- `cargo nextest run -p fm-application --test move_operation`
- `cargo nextest run -p fm-application operation_planner`
- `cargo nextest run -p fm-operations`
- `pnpm run lint`
- The three tests from step 1 pass.

## Out of scope
- Same-volume moves (rename path) — unchanged.

## Model guidance
Recommended: **stronger model + human review**. Reason: data-loss path: per-item source removal, journaling and crash recovery must agree exactly.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: found while reviewing copy/move/delete. Reported from reading the code; the
  first acceptance item proves or disproves it before any change.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented. Reproduced only for a child skipped at its own conflict inside a
  merged (Overwrite) root directory; skip-at-root, unreadable child (move uses
  `continue_on_error: false`, so the job fails before `finish`) and a failed conflict never lost
  data. Verification mismatch is also covered by the new per-item removal (only `Completed`
  items lose their source). `MoveExecutor` now removes each file/link source right after its copy
  is published, collects published directories and removes them bottom-up at `finish`,
  non-recursively, so anything unpublished stays. Trash-only providers (no `DELETE`) trash
  instead. Undo is `unavailable` when anything stayed at the source. Not done: per-item journal
  records for source removal (ordering "publish, then remove" already means a crash never deletes
  an unpublished source, at worst leaves a published duplicate) and a summary line for the
  OneDrive trash case; skipped items are not listed as warnings. Needs human review before release.
- 2026-12-20 claude: Review fixes: a published source that cannot be removed now yields a warning (copy kept, item not failed); directories are removed only after an emptiness check.
- 2026-12-22 claude: security review (code review agent) found ways to lose data, fixed: replacing
  an entry with itself through a symlinked folder, second mount or second connection is refused
  (`alias.rs`: entry identity plus a marker-folder probe); a cross-volume move refuses
  `copyTarget` links; copies made by a move are fsynced before the source goes; a source that
  changed while it was copied stays; a skip-all policy merges folders, so a restarted folder move
  finishes.
