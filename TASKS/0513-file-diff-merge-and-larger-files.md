# 0513 File compare: merge, syntax colours, larger files, images and binary

Status: open
Priority: medium
Subsystem: frontend, backend, comparison
Depends on: 0511

## Context
The file diff (0256) is a good read-only side-by-side view with intra-line highlights and ignore
whitespace/case. Compared with Beyond Compare, Meld, WinMerge or Total Commander's compare, it lacks:
- **Merging**: copying a change left → right or right → left, editing either side, saving.
- Syntax colours (the panes are plain text).
- Files above 2 MB or 100 000 lines (`MAX_DIFF_FILE_BYTES`, `MAX_DIFF_LINES`) are refused: log files
  and data dumps, the files people most often compare, are usually bigger.
- Binary files report only "different at offset N"; there is no hex side-by-side.
- Images have no visual compare.
- No three-way view for files with merge conflicts.

## Acceptance Criteria
- Merge mode: per-hunk "copy to left/right" buttons and keyboard shortcuts, both sides editable
  (CodeMirror merge view or the existing editor), save per side with the file editor's conflict check,
  undo.
- Next/previous change navigation with a change overview ruler.
- Syntax colours from the file type in both panes.
- Large text files: a windowed diff (anchor on unique lines, diff windows of the file) so 1 GB logs
  can be compared, with the same row virtualisation; the hard limits become a setting.
- Binary: hex side-by-side with differing bytes highlighted, jump to next difference.
- Images: side by side, swipe, onion skin and difference blend; size/EXIF differences listed.
- Three-way: a file containing `<<<<<<<` markers (or two files plus a base) opens in a three-pane
  view to resolve conflicts.
- Opening a diff from a folder-compare row (0514) keeps that row's pair.

## Start here
- Backend: `crates/fm-application/src/files/file_diff.rs` (`MAX_DIFF_FILE_BYTES`, `MAX_DIFF_LINES`).
- Frontend: `frontend/src/features/file-diff/file-diff-dialog.ts`, `file-diff-actions.ts`.
- Editor save path with conflict check: `frontend/src/features/editor/file-editor-controller.ts`.

## Steps
One PR each: navigation + syntax, merge, large files, binary, images, three-way.
1. Next/previous change buttons and shortcuts (F7/Shift+F7) plus an overview ruler of changes.
2. Syntax colours: apply the 0511 highlight style per pane by file extension.
3. Merge mode: per-hunk buttons "→" / "←" that copy the hunk; both panes editable (reuse the
   CodeMirror editor component); "Save left"/"Save right" through the file editor service with its
   modified-on-disk check; undo per pane.
4. Large files: backend windowed diff — find unique lines (patience anchors) across the whole files by
   streaming hashes, then diff windows between anchors; the frontend requests windows as it scrolls.
   Limits become settings (`diff.max_file_mb`, default 200).
5. Binary: hex side-by-side (16 bytes per row), differing bytes highlighted, "next difference".
6. Images: side by side, swipe slider, onion skin (opacity slider), difference blend (canvas
   `difference` composite); list size and EXIF differences.
7. Three-way: detect `<<<<<<<`/`=======`/`>>>>>>>` blocks; show ours/theirs/result; per block choose
   ours, theirs or both; save the result.

## Verify
- `cargo nextest run -p fm-application file_diff`
- `pnpm --dir frontend exec vitest run src/features/file-diff`
- `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the compare review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
