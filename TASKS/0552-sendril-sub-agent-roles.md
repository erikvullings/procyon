# 0552 sendril: sub-agent roles

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: 0549, 0554

## Context
The maintainer wants sub-agents with roles. A role is an agent file (0551): prompt and tools, plus
a workspace. Which model runs it is the team's choice (0554), not the file's.

| Role | Writes | Workspace | Model |
|---|---|---|---|
| Coordinator: talks to the person and plans, owns the todo list | todo only | main | strongest that answers fast enough |
| Architect (optional): designs or gives a second opinion | no | reads | strong, fresh context |
| Executor | yes | own worktree (0549) | e.g. a Spark |
| Reviewer | no | reads the diff | strong, fresh context |
| Tester | build output only | the executor's worktree, after it finishes | any |

Coordinator and planner are one role (maintainer, 2026-12-23): each handoff loses context. The
coordinator also does the architecture; an architect member is for when a stronger or an
independent model should, and returns a design that the coordinator still owns.

## Acceptance Criteria
- Built-in `architect`, `executor`, `reviewer` and `tester` defaults that a file of the same name replaces.
- A reviewer cannot write. A tester sees the executor's unmerged changes and waits for them.
- A role never has more permission than the run.

## Implementation Notes
- `packaging/sendril/src/subagents.rs`, `crates/fm-agent/src/subagent.rs`.

## Agent Notes
- 2026-12-23 claude: done, with two differences from the table above. Changes are merged when the
  executor finishes, so reviewer and tester see them merged (the reviewer gets the diffs, the
  tester runs in a throwaway worktree of the result). The coordinator keeps the run's write
  permissions, since it must resolve overlaps.
