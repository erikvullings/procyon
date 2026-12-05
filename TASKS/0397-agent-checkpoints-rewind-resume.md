# 0397 Agent checkpoints, rewind and session resume

Status: open
Priority: medium
Subsystem: backend, agent, frontend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. Every tool file change is already reported as `FileChange` (0367), and chat
conversations persist (0359), but there is no way to undo an agent's changes or rewind to an earlier
point, and resume lives in each host rather than the harness.

## Acceptance Criteria
- Checkpoint per turn: file contents before change + conversation position
- Rewind restores files (with conflict detection if changed since) and/or conversation to a checkpoint
- Harness-level session save/resume used by chat and terminal

## Implementation Notes
- Undo of file changes must not silently overwrite later user edits.

## Agent Notes
- Created from the 2026-12-05 review; not started.
