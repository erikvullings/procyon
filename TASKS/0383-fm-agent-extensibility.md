# 0383 fm-agent extensibility: easy tools and plugins

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. fm-agent (~12k lines, no workspace deps) makes an in-crate tool cheap (one `TypedTool`
+ one `register`), but extending it from outside — new capabilities, plugin tools, toolsets — needs
core edits or string patching. This parent tracks the fixes; no code of its own.

## Acceptance Criteria
- 0384–0389 are done or cancelled with a recorded reason

## Implementation Notes
- Subtasks: 0384 open `ToolContext`, 0385 dynamic tool names, 0386 tool packs, 0387 Lua plugin tools, 0388 `ModelProfile`, 0389 language-neutral nudge.

## Agent Notes
- Closed: 0384–0389 are all done (0384 extension map, 0385 Cow names, 0386 tool packs, 0387 Lua plugin tools, 0388 ModelProfile stub removed, 0389 neutral nudge). No code of its own.
