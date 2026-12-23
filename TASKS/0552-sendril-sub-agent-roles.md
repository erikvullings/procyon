# 0552 sendril: sub-agent roles

Status: open
Priority: medium
Subsystem: agent, cli
Depends on: 0549, 0551

## Context
The maintainer wants sub-agents with roles. A role is an agent file (0551): prompt and tools, plus
a model profile and a workspace.

| Role | Writes | Workspace | Model |
|---|---|---|---|
| Coordinator: talks to the person and plans, owns the todo list | todo only | main | strongest that answers fast enough |
| Executor | yes | own worktree (0549) | e.g. a Spark |
| Reviewer | no | reads the diff | strong, fresh context |
| Tester | build output only | the executor's worktree, after it finishes | any |

Coordinator and planner are one role (maintainer, 2026-12-23): each handoff loses context.

## Acceptance Criteria
- `task` takes an optional `agent` naming an agent file: its prompt, tool limit and profile apply.
- Profile per agent in the config (or front matter `profile:`); unset means as without roles. A
  project file cannot point at an endpoint the person's config does not define.
- Built-in `executor`, `reviewer` and `tester` defaults that a file of the same name replaces.
- A reviewer cannot write. A tester sees the executor's unmerged changes and waits for them.
- A role never has more permission than the run.

## Implementation Notes
- `packaging/sendril/src/subagents.rs`, `crates/fm-agent/src/subagent.rs`.

## Agent Notes
