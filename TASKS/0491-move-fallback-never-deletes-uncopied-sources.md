# 0491 A move that falls back to copy-then-delete never deletes what it did not copy

Status: open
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

## Agent Notes
- 2026-12-20 claude: found while reviewing copy/move/delete. Reported from reading the code; the
  first acceptance item proves or disproves it before any change.
