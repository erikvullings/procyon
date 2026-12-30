# 0562 Comic compression from the context menu

Status: done
Priority: medium
Subsystem: backend, frontend
Depends on: 0560

## Context
Right-clicking a CBR/CBZ file, or a folder that holds comics, should offer "Compress comics". A
dialog sets max compression, overwrite vs copies and related options, saved when changed. The
compressor is the `compress_comics` library (0560, released as v1.2.1). Plugins cannot do this
(ADR 0006), so it is a core operation that runs through the operation engine: cancellable,
journaled, undoable where possible, and it shows in the operation centre.

## Acceptance Criteria
- Context menu on CBR/CBZ files and on folders offers "Compress comics"; it is hidden for other
  selections.
- A dialog offers: quality, target height, resize mode, landscape handling, skip compression,
  minimum savings, and output mode (copy with naming / overwrite with backup). Choices are saved
  as settings when changed.
- Work runs as an operation (new kind), with progress per file, cancellation, and a per-file
  result; it appears in the operation centre.
- Overwrite without backup and any destructive path are refused by the library and surfaced as
  per-file errors, never silently applied.
- Tests: backend planner and executor on temp folders (CBZ and CBR, copy naming, overwrite with
  backup); frontend menu visibility and dialog defaults.
- Parity: browser and Tauri hosts both work (spec rule 9).

## Start here
- `crates/fm-application/src/operations/` (operation planners, e.g. `operation_planner/`).
- `crates/fm-operations/src/scheduler.rs` and `model.rs` (operation kinds and states).
- `crates/fm-application/src/settings/action.rs` (core action ids and their availability).
- Context menu: `frontend/src/features/actions/` and the directory-table menu.
- The library: `/Users/erik.vullings/dev/compress_comics` (tag `v1.2.1`).

## Implementation Notes
- Dependency: `compress_comics` by git tag `v1.2.1` (github.com/erikvullings/compress_comics), `default-features = false` (no clap, indicatif, PDF or EPUB; CBR/CBZ only). Decision in Agent Notes.
  indicatif). Decision recorded in Agent Notes.
- A new `OperationKind::CompressComics`; the library runs per file on a blocking thread, honouring
  the operation's cancellation token, and reports progress per file.
- Settings: a `comicCompression` block in the settings DTO; regenerate with `pnpm api:export` and
  `pnpm api:generate` (never hand-edit generated files).

## Agent Notes
- Created 2026-12-29 from the user's request; follows 0560.
- Decisions (2026-12-29):
  - Git dependency on tag `v1.2.1`, not a vendored copy; the library stays the single source of the
    compression rules.
  - CBR/CBZ only (PDF and EPUB need features that are left out).
  - Overwrite always keeps the original (`<stem>_original.<ext>`), so it can be undone. Overwrite
    without backup is not offered.
  - Library copy naming silently replaces an earlier copy with the same name. Procyon refuses to
    run when the copy it would write already exists, using the library's naming rule.
  - Undo: copies are removed; overwrites restore the original from its backup.
  - Local files only: the library works on native paths.
- Done (2026-12-29). Files: `crates/fm-transport-dto/src/comic_compression.rs` (DTO),
  `crates/fm-application/src/media/comic_compression.rs` (planner, executor, undo, unit tests),
  `crates/fm-application/tests/it/compress_comics_operation.rs` (copy, overwrite + undo, existing copy
  kept, folder discovery, empty folder refused), `frontend/src/features/comic-compression/` (form
  logic, tests, dialog), `frontend/src/models/comic-compression.ts`, OpenAPI and generated client.
- Verified: fm-application/fm-operations/fm-transport-dto tests (one `terminal_assist` test set
  fails intermittently and does not touch this work; passes alone), clippy `-D warnings` on the
  touched crates, `cargo fmt --check`, frontend tsc, full Vitest (515 files, 5568 tests). The staged
  change was also applied to a clean HEAD worktree: `cargo check` for fm-application tests and
  fm-server, and tsc plus the related Vitest files.
- Not verified: a live run in the desktop app, and the Windows path (the library's own CI covers
  its Windows build).
- Library dependency: `compress_comics` at tag `v1.2.1`, `default-features = false`.

