# 0523 Search: ignore rules on request, parallel walk, more archives, remote search

Status: open
Priority: medium
Subsystem: backend, frontend, search
Depends on: none

## Context
Local search walks with `ignore::WalkBuilder` using its defaults (`fm-search/src/engine.rs`). Those
defaults apply `.gitignore`, `.git/info/exclude`, the global git ignore file and `.ignore` files.
`show_hidden` only toggles dotfiles. In a file manager that means a search inside any git repository
silently skips ignored folders and files: `node_modules`, `target`, `dist`, `.env`, logs, whatever
the person's global ignore lists. People search for exactly those files ("where is that build
output?") and get no result, and no hint why. Also:
- The walk is sequential; `WalkBuilder::build_parallel` uses all cores, as `fd` and `ripgrep` do.
- Archive content search covers `.zip`/`.cbz` only (`is_searchable_archive`), although the archive
  provider reads 7z, RAR and tar.
- Remote roots are walked by listing every folder. OneDrive has a server search
  (`/drive/root/search(q=)`), S3 can list a prefix flat, and SSH can run `find`/`grep` (0506).

## Acceptance Criteria
- A search option "respect ignore files (.gitignore, .ignore)", **off by default**, remembered per
  saved search. When on, the result footer says how many entries were skipped by ignore rules.
- Local walks use the parallel walker with the existing cancellation, depth, excluded names and
  progress reporting; results stay deterministic in order after sorting.
- Content search inside archives covers every format the archive provider reads, within the
  existing size and entry limits.
- Remote search: OneDrive name search through Graph (then filtered locally), S3 flat prefix listing,
  SSH `find` (and `grep -rl` for content) when server-side commands are allowed. Listing fallback
  otherwise.
- Benchmark (0440): name search over a 1M-file tree before and after the parallel walk.
- Tests: a gitignored file is found with the option off and skipped with it on; a match inside a 7z.

## Agent Notes
- 2026-12-20 claude: drafted from the search review.
