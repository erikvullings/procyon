# 0385 Dynamic tool names and descriptions without interning

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0383. `AgentTool::name`/`description` return `&'static str`; dynamic tools
(MCP via `SourceToolAdapter`, future Lua tools) go through `crates/fm-agent/src/intern.rs`, which
`Box::leak`s every distinct string for the process lifetime. `ToolRegistry::describe` also takes
`&'static str`.

## Acceptance Criteria
- Names/descriptions are `Cow<'static, str>` or `Arc<str>` across `AgentTool`, `TypedTool` (static stays ergonomic), `ToolSpec`, registry and `SourceTool`
- `intern.rs` removed or no longer used for tool text
- No allocation regressions in the turn hot path (registry built per request)

## Implementation Notes
- Prerequisite for 0387.

## Agent Notes
- Done: `AgentTool::name/description` return `Cow<'static, str>` (`TypedTool` stays `&'static str`, wrapped as `Borrowed`); `ToolSpec` and registry keys are `Cow`; `describe` takes `impl Into<Cow>`; `intern.rs` removed. Static tools allocate nothing per request.
