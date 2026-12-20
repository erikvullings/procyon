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

## Agent Notes
- 2026-12-20 claude: drafted from the compare review.
