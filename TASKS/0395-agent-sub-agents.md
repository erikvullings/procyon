# 0395 Sub-agents with isolated context

Status: open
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
- Created from the 2026-12-05 review; not started.
