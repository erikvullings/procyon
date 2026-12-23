# 0549 sendril: sub-agents on other machines

Status: open
Priority: medium
Subsystem: agent, cli
Depends on: none

## Context
The maintainer has an M4 Max and four DGX Sparks and wants one model to coordinate while sub-agents
run elsewhere. `--sub-agents` asks the coordinator's endpoint and model. `task` is read-only, so the
harness already runs up to four of a reply's calls at once, and a config profile already names an
endpoint and model.

## Acceptance Criteria
- `sub_agent_profiles = [..]` (config) / `--sub-agent-profile NAME` (repeatable): each `task` call
  goes to a free one of these; without it, behaviour is as now.
- Each worker uses its own endpoint, model, tool-calling style and context window.
- A worker that cannot be reached is said so, and the call goes to another or the coordinator.
- Token counts are reported per worker.
- With `--allow-edits` or `--allow-exec`, sub-agents can change files and run commands under the
  same permissions as the coordinator.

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
