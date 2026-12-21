# 0524 Batch rename: chains, swaps, case-only renames, all or nothing

Status: in-progress
Priority: medium
Subsystem: backend, operations
Depends on: none

## Context
Multi-rename (0072, 0149, 0267) builds good proposals in the dialog. The backend then runs
`RenameGroupExecutor`, which renames items one by one in selection order through
`provider.rename`, ignoring the conflict resolution passed in. Common renames therefore fail
partway:
- **Chains.** Renumbering `01.jpg → 02.jpg, 02.jpg → 03.jpg, …` hits an existing name at the first
  step unless the order is reversed.
- **Swaps and cycles.** `a → b, b → a` can never succeed one step at a time.
- **Case-only renames** (`IMG.JPG → img.jpg`) on case-insensitive volumes: the destination "exists"
  (it is the same file); some providers refuse it.
- **Partial failure.** When item 40 of 100 fails, 39 are renamed and the rest are not. Undo exists
  per item, but the folder is left half-renamed.

## Acceptance Criteria
- Before execution the whole batch is validated: duplicate targets within the batch, targets that
  collide with existing files outside the batch, names invalid on the destination filesystem
  (reserved Windows names, `:` on SMB/exFAT, trailing dots and spaces, length limits). Problems
  are shown in the dialog before anything runs.
- Execution order is computed from the rename graph: chains run tail-first; cycles go through
  unique temporary names in the same folder.
- Case-only renames use a two-step rename through a temporary name where the provider needs it.
- All or nothing: on a failure the completed renames are rolled back in reverse order, and the
  operation reports what failed. An "allow partial" option keeps today's behaviour.
- Undo reverts the whole batch as one step.
- Tests: renumber chain, two-element swap, three-cycle, case-only rename on a case-insensitive temp
  volume (macOS CI), forced failure in the middle rolls back.

## Start here
- `crates/fm-application/src/operations/operation_planner/create_rename.rs` (`RenameGroupExecutor`
  ~48, executes in selection order ~145–200).
- Dialog: `frontend/src/features/operations/multi-rename-dialog.ts`, `multi-rename-rules.ts`.

## Steps
1. Add `fn plan_batch(renames: &[(Location, String)], existing: &HashSet<String>, fs: FsRules) ->
   Result<Vec<RenameStep>, Vec<RenameProblem>>` in a new `rename_plan.rs`:
   - problems: duplicate targets in the batch, target equals an existing name outside the batch,
     invalid names (Windows reserved names `CON`, `PRN`, `AUX`, `NUL`, `COM1–9`, `LPT1–9`; characters
     `<>:"/\|?*` on Windows/SMB/exFAT; trailing dot or space; length > 255 bytes);
   - order: build the graph source→target among batch items; emit chains tail-first; break each cycle
     by renaming one member to `.procyon-rename-<uuid>` first and to its final name last;
   - case-only renames on case-insensitive filesystems: two steps via a temporary name.
2. Unit-test `plan_batch`: renumber chain, 2-swap, 3-cycle, case-only, each problem kind.
3. The dialog calls a new validate endpoint and shows problems before "Rename" is enabled.
4. `RenameGroupExecutor` executes the planned steps; on failure, roll back completed steps in reverse.
   Option "allow partial" keeps today's behaviour.
5. Undo records the batch as one entry.

## Verify
- `cargo nextest run -p fm-application rename`; `pnpm --dir frontend exec vitest run
  src/features/operations`; `pnpm api:check`; `pnpm run lint`

## Model guidance
Recommended: **stronger model**. Reason: rename graph ordering, cycle breaking and rollback must be correct on every filesystem.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge.

## Agent Notes
- 2026-12-20 claude: drafted from the multi-rename review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **backend done (ordering, validation, rollback); dialog, undo and the partial option open.** Status in-progress.
  - `rename_plan.rs` (pure): `plan_batch` validates (duplicate targets, empty/too long/forbidden
    characters, Windows reserved names and trailing dot/space on Windows local) and orders the steps:
    chains tail first, cycles through one temporary name, case-only renames always through one.
    Unchanged names are skipped. 8 unit tests incl. a replay that proves no step meets an occupied name.
  - `RenameGroupExecutor` plans one item per step, refuses a target that exists outside the batch,
    names temporaries `.procyon-rename-<uuid>` beside the source, and is all or nothing: a failing
    step rolls back the completed ones newest first and later steps refuse to run.
  - Integration tests (`rename_operation.rs`): chain, swap, three-cycle with no temp left behind,
    case-only, duplicate targets, rollback after a failure in the middle.
  - **Not done:** the dialog validate endpoint and showing problems before "Rename" is enabled (the
    operation fails with a readable message instead); the "allow partial" option (all or nothing is
    now unconditional; needs a DTO field); **undo** of a batch with a chain or cycle: undo verifies
    every original is free up front, which a chain breaks, so it refuses (safely, nothing moves);
    undo as one step is the same operation as before; Windows/SMB name rules only apply to local
    paths on Windows.
- 2026-12-21 claude: **validate endpoint and dialog check.** `POST /api/v1/files/rename/validate`
  (Tauri `validate_rename_batch`, all client adapters) runs `plan_batch` plus an existence check
  for targets outside the batch and answers a list of `{index, kind}` problems (empty, tooLong,
  forbiddenCharacter, reservedName, trailingDotOrSpace, duplicateTarget, alreadyExists). The
  multi-rename dialog asks after a short pause, shows the problem on the row, and keeps Rename
  disabled while the answer is pending or has problems (a failed check does not block). Tests:
  2 backend, 1 dialog; 8 locales.
  - **Still open:** the "allow partial" option; undo of a batch with a chain or cycle; Windows/SMB
    name rules for non-local destinations (only local on Windows are known).
