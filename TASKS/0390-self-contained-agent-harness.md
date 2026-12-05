# 0390 Self-contained agent harness (Claude Code / OpenCode parity)

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Compared with Claude Code / OpenCode the harness lacks command execution, a permission
engine, general file writes, hooks, sub-agents, planning, checkpoints, usage accounting, a headless
mode and user-defined agents/commands. This parent tracks them, ordered by impact; no code of its own.

## Acceptance Criteria
- 0391–0400 are done or cancelled with a recorded reason

## Implementation Notes
- Order by impact: 0391 permissions, 0392 exec, 0393 file writes/glob, 0394 hooks, 0395 sub-agents, 0396 plan/todo, 0397 checkpoints, 0398 usage, 0399 headless, 0400 custom agents/commands.
- Keep fm-agent free of workspace deps; host specifics stay in `fm-application/src/agent_host`.
- Browser/Tauri parity applies to every user-facing piece.

## Agent Notes
- Closed 2026-12-05: 0391–0400 are all done (none cancelled). What each left open is recorded in its own Agent Notes; the notable ones: no live token meter and no cost (by choice: local models), only one-turn tool limits for custom agents and no `model` key, no terminal file rewind and no UI to force over a rewind conflict, `fm-cli agent` has no OS-keychain credentials and no cassette evals, sub-agents are read-only (step limit 24), and none of it was exercised against a live model beyond the scripted and cassette tests.
