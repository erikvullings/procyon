# 0404 One rule for how a tool reaches a capability

Status: done
Priority: low
Subsystem: backend, agent, docs
Depends on: 0384, 0391, 0396

## Context
Issue 4 of the 2026-12-06 architecture review. `ToolContext` grew to 16 typed slots although
`Extensions` (0384) exists for capabilities the harness does not ship. No rule said which to use.

## Acceptance Criteria
- A written rule: a new capability is an `Extensions` value; a typed slot only for what the loop or
  the permission policy must read before a call
- The rule is enforced where the next slot would be added

## Agent Notes
- ADR 0013 states the rule and classifies the existing slots (loop-owned, gates, core,
  grandfathered `sub_agents` and `plan`). No slot was moved: the review asked for a rule, not a
  migration.
- `tool_context_slots_are_a_closed_set` parses the `ToolContext` struct and fails with a pointer
  to the ADR when a slot is added or removed.
- Doc comments on `ToolContext` and `Extensions` now say the same thing; the old `Extensions`
  text still listed the slots as "for capabilities the harness ships tools for".
