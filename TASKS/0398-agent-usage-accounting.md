# 0398 Token usage and cost accounting for agent turns

Status: open
Priority: medium
Subsystem: backend, agent, llm, frontend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. `run_turn` does not track tokens; compaction (`compact.rs`,
`COMPACT_AT_PERCENT`) is not driven by provider-reported counts, and the person sees no context
meter or cost.

## Acceptance Criteria
- `TurnHost::generate` can report usage (input/output/cached tokens) when the provider returns it; estimate otherwise
- Turn and conversation totals emitted as events; context-fill meter in chat/terminal
- Compaction triggers on real counts when available; optional per-profile price table for cost

## Implementation Notes
- Usage extraction belongs to the LLM transport (0377).

## Agent Notes
- Created from the 2026-12-05 review; not started.
