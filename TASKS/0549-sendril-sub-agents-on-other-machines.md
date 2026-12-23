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

## Implementation Notes
- `packaging/sendril/src/subagents.rs` (`Sidekicks` holds one request), `config.rs` profiles.
- Workers stay read-only; parallel edits would need separate working copies.

## Agent Notes
- 2026-12-23 claude: asked for by the maintainer; not yet decided whether it is part of 0.3.0.
