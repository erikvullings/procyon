# 0524 Batch rename: chains, swaps, case-only renames, all or nothing

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the multi-rename review.
