# 0510 More conflict choices: older, size, rename existing, resume

Status: done
Priority: low
Subsystem: backend, frontend, operations
Depends on: none

## Context
Conflict resolution offers Skip, Overwrite and Rename new, plus the policy KeepNewer. File managers
people switch from (Total Commander, Directory Opus, Explorer's "compare info") also offer
choices that save a second pass:
- overwrite only if older (one-way update);
- overwrite if the size differs (re-copy broken files);
- **rename the existing** file and copy the new one (keep both, the new one keeps its name);
- **resume** a destination that is a shorter prefix of the source (an earlier copy made outside
  Procyon or interrupted), now that providers support offset writes (0303).

## Acceptance Criteria
- New `ConflictPolicy`/`ConflictResolution` values: `OverwriteOlder`, `OverwriteIfSizeDiffers`,
  `RenameExisting`, `Resume` (offered only when the destination is shorter and the providers can
  append; verified by comparing the overlapping prefix's hash before appending).
- The conflict dialog shows both sides' size and date with the difference highlighted, and "apply
  to all" per choice.
- Undo evidence covers `RenameExisting` (rename back) and `Resume` (truncate back).
- Tests for each choice in the planner test suite, including directories merged with mixed choices.

## Start here
- `crates/fm-operations/src/model.rs`: `ConflictPolicy`, `ConflictResolution`.
- Planner: `crates/fm-application/src/operations/operation_planner/copy_item.rs` (conflict handling).
- Dialog: `frontend/src/features/operations/conflict-dialog.ts`, `conflict-dialog-state.ts`.

## Steps
1. Add variants `OverwriteOlder`, `OverwriteIfSizeDiffers`, `RenameExisting`, `Resume` to both enums
   (serde names in camelCase; DTO + OpenAPI regenerated).
2. Implement in `copy_item.rs`:
   - `OverwriteOlder`: overwrite only if destination mtime < source mtime − tolerance (2 s).
   - `OverwriteIfSizeDiffers`: overwrite only if sizes differ.
   - `RenameExisting`: rename the existing destination with the same suggested-name logic used for
     "rename new", then copy.
   - `Resume`: only when destination is shorter and both providers support offset writes; hash the
     destination and the same-length source prefix; if equal, append the rest; else fall back to
     overwrite after asking.
3. Undo evidence: `RenameExisting` records the rename; `Resume` records the original length.
4. Dialog: show both sides' size and date with differences highlighted; buttons for the new choices;
   "apply to all".

## Verify
- Planner tests per choice and a merged-directory test with mixed choices.
- `cargo nextest run -p fm-application conflict`, `-p fm-operations`; `pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/operations`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **two comparing policies done; the rest open.** Status in-progress.
  - New `ConflictPolicy` / `OperationConflictPolicyDto` values `overwriteOlder` and
    `overwriteIfSizeDiffers` (model, event payload, DTO, OpenAPI and client regenerated, mapped in
    history, coordinator and recovery). `conflicts::resolution_by_comparison` decides a file
    conflict from both entries: replace when the destination is older than the source (2 s
    tolerance) or has another size, else skip; unknown time or size asks as before. In a copy a
    folder conflict merges; in a move a folder conflict still asks (replacing would delete it).
  - Tests: older / newer / same-time and size differs / equal, through the copy executor.
  - Also fixed from 0503: the BOM-less UTF-16 sniff now needs 16 bytes, since `ab\0cd` made the
    binary-diff test treat a tiny binary file as text.
  - **Not done:** `RenameExisting` and `Resume` (new `ConflictResolution` values, undo evidence,
    prefix-hash check); choosing the policies in the UI (the copy/move conflict dialog and sync
    profiles still offer only ask/skip/overwrite/keep both); both sides' size and date with the
    difference highlighted in the dialog; "apply to all" per choice; mixed-choice merged-directory
    test. Space planning treats the new policies like "ask" (conservative).
- 2026-12-21 claude: **`RenameExisting` done for copy and move.** New `ConflictResolution` /
  `ConflictResolutionDto` value: the existing destination is renamed to the next free
  `name (copy N)` and the new item takes the name (`CopyExecutor::rename_existing`; move reuses it).
  Link, split/combine and geo-transform fail with a clear message for it, so the dialog offers
  "Rename existing" only while the pending operation is a copy or move. Undo is reported
  unavailable afterwards (as for an overwrite). Test: `rename_existing_moves_the_old_file_aside_...`.
  - **Still not done:** `Resume` (prefix-hash check, append write, truncate-back undo); undo evidence
    that renames back; choosing the comparing policies in the UI/sync profiles; highlighted
    differences; per-choice "apply to all"; mixed-choice merged-directory test.
- 2026-12-21 claude: **all of 0510 done.** Status done.
  - `ConflictResolution::Resume` (DTO `resume`): the existing destination is proven to be the start of
    the source (`prove_resume`, byte-for-byte prefix compare), then the rest is appended in place by
    streaming (also for local-to-local, whatever the copy strategy), and the result is verified. It
    never touches a destination that is not a prefix (the reason is reported and the person is asked
    again). Only providers with `random_write` can resume (local today).
  - Undo evidence: `UndoAction::TruncateBack` (new provider method `truncate`, local implements it)
    cuts a resumed file back to its old length; `UndoAction::RestoreRenamed` removes the copy that
    took a name and moves the displaced file back (`RenameExisting` on files; a folder or a move still
    reports undo unavailable).
  - Dialog: both sides' size and date with the differing size/date highlighted and "(newer)" /
    "(older)" (2 s tolerance), a "Resume the copy" button offered only for a shorter destination file
    in a copy. "Apply to all" already applies to whichever button is pressed, so it is per choice.
  - The comparing policies (`overwriteOlder`, `overwriteIfSizeDiffers`) are offered in the
    copy/move confirmation dialog, in sync profiles and in the default conflict setting (settings and
    DTO enums gained both values).
  - Tests: resume appends and undo truncates, a non-prefix destination is refused and asked again,
    a merged folder with a different choice per file (overwrite, skip, rename existing, new), undo of
    rename-existing, dialog differences and the resume button.
