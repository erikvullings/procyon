# 0470 Progressive MCP tool disclosure and protocol version negotiation

Status: partial (core done; setting and persistence open)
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

## Start here
- `crates/fm-mcp/src/client.rs` (initialize, protocol version), `crates/fm-mcp/src/source.rs` (tools
  offered to the registry).
- `crates/fm-agent/src/source.rs` (`SourceRegistry`), `crates/fm-agent/src/registry.rs`.
- Settings: `crates/fm-settings/src/mcp.rs`.

## Steps
1. In `fm-mcp/src/client.rs` replace the single pinned version with
   `const SUPPORTED_VERSIONS: &[&str]` (newest first). Send the newest; accept any listed version the
   server answers with; otherwise fail with "server speaks X, Procyon supports A, B, C". Unit-test the
   table.
2. Add a setting `mcp.tool_search_threshold` (default 40) in `crates/fm-settings/src/mcp.rs`.
3. In `fm-agent/src/source.rs`: when the number of source tools exceeds the threshold, register two
   built-in tools instead of the source tools: `tool_search { query }` (returns up to 10 lines
   `name — description`, lexical match on name and description) and `load_tools { names: [..] }`
   (makes those tools visible for the rest of the session).
4. Loaded tools keep their permission rules; loading never auto-approves.
5. Persist the loaded set in the session so it survives a reload.

## Verify
- Test: 100 fake source tools → the composed prompt contains `tool_search` and none of the 100;
  search + load + call works.
- `cargo nextest run -p fm-mcp` and `cargo nextest run -p fm-agent source`
- `pnpm run lint`

## Decisions
- No embedding match in this task; lexical only.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented.
  - Versions: `fm-mcp::SUPPORTED_VERSIONS` (`2025-06-18`, `2025-03-26`, `2024-11-05`), newest offered;
    `negotiate` accepts any listed answer, else `McpError::Version(answered, "<list>")`. The HTTP
    transport sends the negotiated version in `MCP-Protocol-Version` (`Transport::set_protocol_version`).
    Table test in `version.rs`, connect test for the older versions. Not tested against real servers
    of 2024-11-05 (its HTTP+SSE transport differs; stdio only uses the shared methods).
  - Disclosure: `SourceRegistry::install_disclosed` + `DisclosedSourcesPack`. Over the threshold
    every source tool not loaded is registered but *hidden* (reuses `ToolRegistry::set_hidden`), so
    it is out of the prompt/specs yet callable at once; `tool_search { query }` (lexical, name hits
    weigh 3, description 1, max 10 lines `name — description`) and `load_tools { names }` (max 8;
    returns description and schema, records the names in `LoadedTools`) are added. Loaded tools are
    visible in later requests of the conversation (`ConversationLedger::loaded_tools`). Loading
    grants nothing: the tools stay `External` and ask as before; a test checks approval and denial.
    Tests: 100+ tools => only the two search tools in prompt and specs; search, load, call, next
    request; no match; thresholds 0/101/500 unchanged, 100 hides.
  - Deviations / not done: threshold is a constant (40) with env override
    `PROCYON_TOOL_SEARCH_THRESHOLD` (0 = off), not the `mcp.tool_search_threshold` setting (needs
    settings + DTO + api:export; the other agent has DTO edits pending). The loaded set lives in the
    ledger (memory), so it does not survive an app restart; a hidden-but-called tool is still
    callable, so a restart costs one `tool_search`. No embedding match (as decided).
