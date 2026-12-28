# 0526 Git actions on files: diff, stage, discard, commit, history

Status: done
Priority: low
Subsystem: frontend, backend, git
Depends on: 0513

## Context
Procyon shows git status per file (0135), the branch in the status bar and switches branches and
syncs with the remote (0331). The next questions people ask while looking at a changed file in a
pane are not answered in place: what changed, and can I undo, stage or commit it? Today that means
leaving for a terminal or a git client.

## Acceptance Criteria
- On a modified file: "Compare with HEAD" opens the file diff (0513) with the committed version on
  the left; "Discard changes" restores it after a confirmation that names the file, and goes
  through the trash or keeps a backup copy so it can be undone.
- Stage/unstage selected files; a small commit box (message, amend option) for staged files in the
  current repository; hooks run as git runs them.
- "File history": the commits that touched the file, each openable as a diff.
- Works through `gix` or the system `git`, matching how 0135/0331 already talk to git; respects the
  existing performance budget for large repositories.
- Tests against a temporary repository: discard is undoable, stage/commit, history listing.

## Start here
- Git status: `crates/fm-vcs-status/` and the branch/sync code from task 0331 (read
  `TASKS/0331-*.md` for its module).
- File diff dialog: `frontend/src/features/file-diff/file-diff-dialog.ts` (0513).

## Steps
1. Use the same git access as `fm-vcs-status` (check whether it uses `gix` or the `git` binary and
   follow it).
2. "Compare with HEAD": read the blob at `HEAD:<path>` into a temp location and open the diff dialog
   with it on the left.
3. "Discard changes": confirmation naming the file; first copy the current file to the trash (so it can
   be restored), then restore from HEAD.
4. Stage/unstage selected files; a commit box in a small panel (message, "amend"); run with hooks.
5. "File history": `git log --follow -- <path>` (or the gix equivalent), each commit openable as a diff
   against its parent.

## Verify
- Tests in a temp repository: discard restorable from trash; stage/commit; history lists commits.
- `cargo nextest run -p fm-vcs-status` (or the crate that owns 0331); `pnpm --dir frontend exec vitest
  run src/features/file-diff`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the git review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: implemented. Reads use libgit2 (`fm-vcs-status`: `files.rs`, `history.rs`), writes the
  system `git` (`command.rs`). Commit is the cancellable `gitCommit` operation and the only action
  that runs hooks. Choices and limits:
  - Discard needs a trash; without one it is refused. A staged version that differs from both HEAD
    and the worktree is backed up too.
  - A `filter.*` program defined by the repository's own config (not the person's) refuses
    stage/unstage/discard.
  - Compare shows the raw committed blob (an LFS file shows its pointer). Copies are written to
    `<gitdir>/procyon-compare/` and pruned after 24 h.
  - The mock runtime has one working tree, `Documents/Projects`.
  - Not hand-tested: the Tauri host and the real trash; Windows not run.
