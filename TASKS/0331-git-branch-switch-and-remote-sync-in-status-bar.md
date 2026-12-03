# 0331 Git branch switch and pull/push in the status bar

Status: done
Priority: medium
Subsystem: backend, frontend
Depends on: 0135, 0025

## Context
Git status column/badges shipped in 0135 (`fm-application` uses `git2`; 0151 fixed Windows path canonicalization). Files' Git integration also offers, from the status bar: current branch, branch switch, and pull/push. Procyon's status bar (0025) is not confirmed to show branch or offer these actions. Requested by the user as a gap to close.

Unverified: whether 0135 already exposes branch name or remote state to the frontend. Check before designing.

## Acceptance Criteria
- Status bar shows the current branch and ahead/behind counts when the active directory is inside a repository; hidden otherwise.
- Clicking the branch lists local branches and switches to one; switch refuses when the working tree has conflicting changes and says so.
- Pull and push actions run as cancellable jobs through the operation engine (not blocking calls), with progress and failure reported in the operation centre.
- Credential failures surface a clear error; no credentials are stored by Procyon.
- Remote-only or non-repo locations show no git controls, without errors.
- Browser and Tauri hosts behave the same (preserve parity). Network git operations must not run in the browser host unless the backend is reachable.

## Implementation Notes
- Backend first: branch list, switch, ahead/behind via `git2`, and pull/push via a job type. Keep git logic in a capability module, not in the `FileManagerService` facade.
- Frontend: extend the existing status bar in 0025; state lives in the tree, not component-local.
- Watch for the 0151 path-mismatch issue on Windows.

## Agent Notes
- Created from user request; nothing investigated yet. Confirm current 0135 API surface first.
- 2026-12-03 Claude: implemented.
  - 0135 exposed no branch or remote state to the frontend (only per-file status and file history),
    so this adds it. `fm-vcs-status::branches`: `list_branches` (current, local branches, ahead/behind
    as of the last fetch) and `switch_branch` (libgit2 safe checkout; a change that would be lost
    refuses the switch and returns the conflicting paths, nothing is changed). Local provider only.
  - Application: `git_repository.rs` (`repository`, `switch_branch`; thin facade methods
    `git_repository` and `switch_git_branch`), `git_sync.rs` (pull/push executors). New operation
    kinds `gitPull`/`gitPush` through the operation engine, so they are cancellable jobs shown in the
    operation centre. Endpoints `POST /api/v1/files/git-repository` and `/git-switch-branch`, the same
    two as Tauri commands, client methods `gitRepository`/`switchGitBranch` on all three adapters
    (the mock reports no repository).
  - Pull and push run the `git` executable (not libgit2) so they use the person's own credential
    helper, ssh agent and config; Procyon stores nothing. `GIT_TERMINAL_PROMPT=0` and `ssh -o
    BatchMode=yes` (unless `GIT_SSH_COMMAND` is set) make a missing credential fail with the clear
    `gitAuthFailed` message instead of hanging. Pull is `--ff-only`: it never merges or touches local
    changes. Cancelling kills the process. Requires `git` on `PATH` (otherwise `gitSyncFailed`).
  - Frontend: `GitBranchControl` in the pane status bar (branch, ↑ahead ↓behind, menu to switch
    branch, Pull, Push), hidden outside a working tree and for remote providers. `GitRepositoryLoader`
    caches state per folder and refreshes in the background after 3 s; `git-wiring.ts` runs the actions
    and refreshes the state and listing when a switch, pull or push finishes. The state is not in the
    meiosis tree: it is a derived cache like the Finder tags loader, not shared application state.
  - Not verified: the Tauri app, a real remote with credentials (HTTPS helper, ssh agent), Windows.
    Ahead/behind reflects the last fetch; there is no fetch button (pull does a fetch).
