# 0510 More conflict choices: older, size, rename existing, resume

Status: open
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
