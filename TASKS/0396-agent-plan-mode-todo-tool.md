# 0396 Plan mode and todo tool for long agent tasks

Status: open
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
- Created from the 2026-12-05 review; not started.
