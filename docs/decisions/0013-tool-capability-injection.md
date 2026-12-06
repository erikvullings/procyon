# 0013 How a tool reaches a capability

Status: accepted

## Context

A tool reaches what it needs (files, the web, a todo board) through `fm_agent::ToolContext`. Two
mechanisms exist: typed `Option<&dyn …>` slots on the context, and the typed `Extensions` map
(task 0384). The slots grew from 8 to 16 as tasks 0391–0396 added gates, commands, sub-agents and
the plan board, although `Extensions` was written for exactly "a new capability the harness does
not ship". A new capability had no obvious home and every one widened the interface and the
assembly in `agent_host/session.rs` (architecture review, 2026-12-06).

## Decision

A new capability goes into **`Extensions`**. It gets a typed slot on `ToolContext` only when the
harness itself must read it before a call: the permission policy or `run_turn` (a gate that
decides whether the call runs, or a channel `run_turn` sets for each call). A tool that merely
*uses* a capability does not qualify, however many tools share it.

The slots that exist today stay; they are the closed set the guard test in `tool.rs` lists:

| Kind | Slots |
| --- | --- |
| Loop-owned, set by `run_turn` for each call | `progress`, `approvals`, `approved` |
| Gates the policy decides on | `permission_gate`, `source_gate`, `changes`, `web`, `commands` |
| Core capabilities the harness ships tools for | `skills`, `notes`, `files`, `documents`, `side_model` |
| Grandfathered (tools use them; no gate needs them) | `sub_agents`, `plan` |
| The escape hatch | `extensions` |

`sub_agents` and `plan` predate this rule; they move to `Extensions` when something else touches
them, not before.

## Consequences

- Adding a slot fails `tool_context_slots_are_a_closed_set`; the test's message points here. Add
  the capability to `Extensions` instead, or amend this record with the reason a gate needs it.
- A capability only one tool pack uses can skip both and go into the tool's constructor.
- Hosts assemble `Extensions` in one place, so a new capability is one `with(...)` call.
