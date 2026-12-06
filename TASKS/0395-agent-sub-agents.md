# 0395 Sub-agents with isolated context

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0386

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. Large tasks fill the main conversation. `SideModel` (`summarize_file`)
already runs a separate model call for one narrow purpose; there is no general sub-agent.

## Acceptance Criteria
- `task` tool starts a nested turn with its own conversation, a restricted tool pack and a step budget, returning only its final answer
- Read-only sub-agents may run concurrently; their progress shows as nested steps
- Cancellation propagates; usage counted toward the parent (0398 if present)

## Implementation Notes
- None yet.

## Agent Notes
- Done. `fm-agent/src/subagent.rs`: the `task` tool (`description`, `prompt`, optional `max_steps`, clamped to the host limit, default 12) runs a nested `run_turn` on its own conversation and returns only the final answer; the step line nests the sub-agent's steps (`  ↳ …`) and progress is reported live. The host provides the `SubAgents` trait on `ToolContext.sub_agents` (a slot, not `Extensions`, because it borrows the generator): its model, a read-only registry (`agent_host/sub_agents.rs`: files, skills, web when allowed, no `task`), turn options (profile, redaction) and cancellation, which stops every sub-agent with the parent turn. `task` is `ReadOnly`, so several calls in one reply run side by side under the normal concurrency limit. The nested turn has no policy, hooks, changes, commands or source tools. `SubAgentsPack` installs it (`PackPolicy::sub_agents`, on for chat and terminal). Usage accounting toward the parent is not done: 0398 does not exist yet. Not verified with a live model.
