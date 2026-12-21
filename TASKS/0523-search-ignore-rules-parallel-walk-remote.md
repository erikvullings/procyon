# 0523 Search: ignore rules on request, parallel walk, more archives, remote search

Status: in-progress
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

## Start here
- `crates/fm-search/src/engine.rs` (`ignore::WalkBuilder::new` at ~815 and ~878 with default ignore
  rules), `crates/fm-search/src/archive_scan.rs` (`is_searchable_archive`, ZIP/CBZ only).
- Search request model: `crates/fm-search/src/` (request struct) and the search dialog in
  `frontend/src/features/search/`.

## Steps
1. Add `respect_ignore_files: bool` (default false) to the search request and the saved-search model.
2. In both `WalkBuilder` uses, call `.git_ignore(v).git_global(v).git_exclude(v).ignore(v)
   .parents(v)` with `v = respect_ignore_files`; `hidden(!show_hidden)` stays.
3. When on, count skipped entries (use `WalkBuilder::filter_entry` around the ignore check, or walk a
   second time only for the count when the option is on — record the choice) and show
   "N skipped by ignore rules" in the result footer.
4. Switch to `build_parallel()` with a visitor that sends results through a channel; keep
   cancellation, max depth, excluded names and progress; sort results at the end as today.
5. Archive search: extend `is_searchable_archive` and the scanner to every format the archive provider
   reads (7z, RAR, tar.*), via `fm-archive` readers, within the existing limits.
6. Remote search: OneDrive `GET /drives/{d}/root/search(q='…')` then local filtering; S3 flat
   `ListObjectsV2` without delimiter; SSH `find` from 0506 when allowed; otherwise listing.
7. Benchmark name search on a 1M-file tree (0440 harness) before/after the parallel walk.

## Verify
- Tests: a gitignored file is found with the option off and skipped with it on; a match inside a 7z.
- `cargo nextest run -p fm-search`; `pnpm api:check`; `pnpm --dir frontend exec vitest run
  src/features/search`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the search review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **ignore option done in the engine; the rest open.** Status in-progress.
  - `SearchOptions.respect_ignore_files` (default **false**) drives `.ignore`, `.gitignore`, global
    git ignore, `.git/info/exclude` and parent rules in both local walks; `standard_filters(false)`
    first, `hidden` still follows `show_hidden`. This changes behaviour: a search used to skip
    git-ignored folders silently, now it finds them unless the option is on.
  - Test: a gitignored file is found with the option off and skipped with it on.
  - **Not done:** the option in the search request DTO, saved searches and the dialog (the callers
    pass `false`); the "N skipped by ignore rules" footer; the parallel walker; 7z/RAR/tar content
    search; OneDrive/S3/SSH remote search; the 1M-file benchmark.
- 2026-12-21 claude: **the ignore option reaches the search request and the dialog.**
  `SearchScope.respect_ignore_files` (domain, `SearchScopeDto`, saved searches via the settings
  mapping; absent in old files means off) feeds `SearchOptions`; Find Files has a "Respect ignore
  files" checkbox that is saved and restored with saved searches. Tests: DTO default/round trip,
  `searchQueryFromParams` scope (on, and turned off again on a re-run), dialog params.
  - **Still open:** "N skipped by ignore rules" footer; parallel walker; 7z/RAR/tar content
    search; OneDrive/S3/SSH remote search; the 1M-file benchmark.
