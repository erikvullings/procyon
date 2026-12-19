# 0470 Progressive MCP tool disclosure and protocol version negotiation

Status: open
Priority: medium
Subsystem: backend, agent, mcp
Depends on: none

## Context
`fm-mcp` offers every tool of every connected server to the registry, so each prompt carries all
their schemas. Three ordinary MCP servers can add 50+ tools and several thousand tokens per call,
and small models choose worse among many tools. MiniMax Code switches to a `tool_search` tool once
a catalogue exceeds 64 tools. `fm-mcp` also pins one protocol version and refuses servers that
answer with another, which breaks with servers that moved on.

## Acceptance Criteria
- Above a threshold (setting, default 40 source tools) source tools are hidden from the prompt and a
  `tool_search` tool lists matching tools (name, one-line description) for a query; `load_tool`
  (or a search result) makes the chosen tools visible for the rest of the session.
- Matching uses names and descriptions (lexical); optional embedding match through the semantic
  library when it is available.
- Hidden tools keep their permission rules; loading a tool never grants it.
- `fm-mcp` sends its latest supported version and accepts any version from a supported list the
  server answers with; unsupported versions get a clear error naming both.
- Tests: 100 fake tools ⇒ only `tool_search` in the prompt; search + load + call works; version
  negotiation table.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
