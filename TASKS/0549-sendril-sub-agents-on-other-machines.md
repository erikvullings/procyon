# 0549 sendril: sub-agents on other machines

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: 0554

## Context
The maintainer has an M4 Max and four DGX Sparks and wants one model to coordinate while sub-agents
run elsewhere. `--sub-agents` asks the coordinator's endpoint and model. `task` is read-only, so the
harness already runs up to four of a reply's calls at once, and a config profile already names an
endpoint and model.

## Acceptance Criteria
Which machine runs what is set by the team (0554); this task lets members change things.
- With `--allow-edits` or `--allow-exec`, sub-agents can change files and run commands under the
  same permissions as the coordinator, several at once on different endpoints.
- Their changes reach the workspace through the coordinator, and overlaps are reported.

## Implementation Notes
- `packaging/sendril/src/subagents.rs` (`Sidekicks` holds one request), `config.rs` profiles.
- Writing sub-agents (maintainer, 2026-12-23): tools run locally, only the model is remote. They
  inherit `--allow-edits`, `--allow-exec`, sandbox and permission rules; approvals queue one at a
  time; the coordinator gives each its own files. `task` is declared read-only in
  `sendril_agent::subagent`, which must not stay so for a writing one while keeping them concurrent.
- In a git repository a writing sub-agent works in its own worktree (maintainer, 2026-12-23), the
  person's uncommitted changes copied in; its diff goes back to the coordinator, which applies it and
  resolves overlaps. Outside git it shares the folder. To decide: shared build caches (a `target/`
  each is slow and large), ignored files that are missing, and sandbox write access to the
  repository's `.git`.

## Agent Notes
- 2026-12-23 claude: asked for by the maintainer; not yet decided whether it is part of 0.3.0.
- 2026-12-23 claude: roles for these workers are 0552.
- 2026-12-23 claude: `sub_agent_profiles` dropped: team members (0554) say which profiles they use.
- 2026-12-23 claude: done. `worktree.rs`: `git worktree add --no-checkout` plus `read-tree`, files
  copied and compared by sendril, so no hook or filter of the repository runs. Decided: build
  caches and ignored files are not copied; secret files neither; `.git` stays read-only in the
  sandbox. Merge is per file (`git merge-file`); overlaps are reported and the worktree kept, as is
  that of a job that did not finish. Harness: `run_sub_agent`, `SubAgents::workplace`,
  `starts_early` (sendril-agent 0.1.5).
  Review fixes: git may fetch nothing (a partial-clone config ran its `uploadpack` command); the
  worktree's git dir is recorded at creation, never read from its `.git`; worktrees live in the
  state folder, not temp; links are refused; sub-agent commands hide the real workspace's secrets.
  Outside git there is no isolation.
