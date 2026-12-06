# 0396 Plan mode and todo tool for long agent tasks

Status: done
Priority: medium
Subsystem: backend, agent, frontend
Depends on: 0391

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. Long multi-step requests have no shared plan the person can follow, and no
mode where the agent investigates and proposes without changing anything.

## Acceptance Criteria
- `todo` tool keeping an ordered list with statuses, shown live in chat and terminal
- Plan mode (a 0391 mode): read-only tools only, ends with a plan the person approves before execution
- Plan survives compaction

## Implementation Notes
- None yet.

## Agent Notes
- Done (backend; no new frontend). `fm-agent/src/plan.rs`: `PlanBoard` (todo list, approved plan, per-turn approval flag) and two tools. `todo` replaces the whole ordered list (`content`, `status` pending|in_progress|completed; class Read so every mode allows it) and its step line is the checklist, so chat and terminal show it live as an ordinary (multi-line) step; there is no dedicated panel yet. `exit_plan_mode(plan)` is offered only in plan mode (`PackPolicy::plan_mode`, set from the request policy), asks the person through the existing approval card (kind ToolCall, the plan as the card text) and, once approved, ends plan mode for the rest of the turn (`TurnOptions::after_plan_mode`, set to Ask by the session); declined, the model is told to wait and revise. Plan mode itself is the 0391 mode. Survives compaction: the approved plan and todo list are part of the system prompt (`PlanBoard::prompt_section`), not the conversation. Boards live in memory per conversation or terminal session (`agent_host/plan_boards.rs`, 256 kept), so they are lost on restart. A plan approved with "this session" on the card is remembered like any tool grant. Not verified with a live model or in the UI.
