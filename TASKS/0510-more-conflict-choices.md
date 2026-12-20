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

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review.
