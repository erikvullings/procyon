# 0526 Git actions on files: diff, stage, discard, commit, history

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the git review.
