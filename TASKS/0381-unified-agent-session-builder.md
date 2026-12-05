# 0381 Unify chat and terminal agent sessions in agent_host

Status: done
Priority: high
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. Two `TurnHost` impls — `ChatTurn` (`crates/fm-application/src/chat_agent.rs:304`)
and `TerminalTurn` (`crates/fm-application/src/terminal_assist/mod.rs:581`) — each repeat the same
setup: build registry (`read_only_registry`/`command_registry` + `register_file_changes`),
`registry.remove`/`describe` patches, `sources.install`, `project_context` (skills, notes,
AGENTS.md), `tool_calling` + `ModelProfile`, system-prompt composition, `ToolContext` assembly,
`run_turn`, event mapping.

## Acceptance Criteria
- One `agent_host::AgentSession` (or builder) owns registry assembly, prompt composition, context assembly and running the turn; chat and terminal supply only their differences (interrupt type, intro text, event mapping, conversation storage)
- No behaviour change: existing chat and terminal agent tests and cassettes pass
- Net line reduction recorded in Agent Notes

## Implementation Notes
- Prerequisite for 0386 (tool packs) and 0399 (headless agent).
- Read 0339, 0353–0355, 0359, 0367, 0370, 0371 Agent Notes.

## Agent Notes
- Created from the 2026-12-05 review.
- 2026-12-05 done. New `crates/fm-application/src/agent_host/session.rs`: `AgentTooling` (shared
  deps), `AgentSession::open` (describes `read_file`, drops `web_fetch` unless allowed, installs MCP
  sources, reads skills/instructions, picks tool calling), `system_prompt(intro, question)` (intro →
  folder instructions → untrusted-results note → model dialect notes → tools/skills),
  `tool_specs()`, `take_source_notes()`, and `run(generator, host, RunScope, on_event)` which builds
  the whole `ToolContext` (folder, skill documents, side model, web reader, `FolderChanges`, source
  gate, permission gate) and calls `run_turn` with secret redaction. `STEP_LIMIT_ANSWER` shared.
- `chat_agent::run` and `terminal_assist::ask_turn` now keep only their differences: registry
  (interrupt type), intro text, `TurnHost` (conversation storage), event → DTO mapping, interrupt
  handling. `ChatTooling::agent()` / `TerminalHost::agent()` project to `AgentTooling`.
- Behaviour notes: prompt section order is now identical for both hosts (instructions before the
  untrusted-results note; the terminal's session-root note moved into the intro, before the tool
  list). The terminal now opens the session after validating the question, so MCP source notes are
  emitted after an early decline/cancel return instead of before; compaction gets its own
  `ModelSideCalls` (one extra `context_window` lookup). The terminal test that called `ask_prompt`
  now asserts on `registry.prompt_for`.
- Line count: callers −261/+194; the new module is 231 lines with docs, so net +164 lines — the gain
  is one place to change registry/context/prompt assembly (0386 and 0399 build on it), not size.
- Tests: all 1,996 fm-agent/fm-settings/fm-application tests pass.
