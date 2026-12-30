# 0470 Progressive MCP tool disclosure and protocol version negotiation

Status: done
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
- 2026-12-20 claude (follow-up, after the person pointed out 2025-11-25 and 2026-07-28): read the
  2026-07-28 spec (changelog, versioning, stdio and Streamable HTTP bindings, schema) and implemented
  it in `fm-mcp`; the earlier "versions" bullet above is superseded.
  - `PROTOCOL_VERSION = 2026-07-28` (stateless), `LEGACY_VERSIONS` = 2025-11-25, 2025-06-18,
    2025-03-26, 2024-11-05. `McpClient::connect` probes `server/discover` (10 s max): a result listing
    2026-07-28 => stateless; listing only known handshake versions, an `UnsupportedProtocolVersion`
    (-32022) error with such a list, any other error, an answer that is no discover result, or no
    answer => `initialize` (offers 2025-11-25); a list with nothing in common => `McpError::Version`
    naming both lists; a closed or unreachable connection is not retried with a handshake.
  - Stateless: every request gets `_meta` (`io.modelcontextprotocol/protocolVersion`, `clientInfo`,
    `clientCapabilities: {}`); no `initialize`, no `notifications/initialized`, no session or GET
    stream; HTTP sends `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name` (base64 sentinel when not
    plain ASCII) and `Mcp-Param-*` from `x-mcp-header` (a tool whose annotations break the rules is
    left out, with a warning); failed HTTP responses keep their JSON-RPC error body
    (`McpError::Rpc` now has `data`); on a timeout the response stream is dropped, no cancel POST.
    `resultType: "input_required"` becomes a tool error (no sampling/elicitation offered).
  - No push notifications in that revision, so `follow` re-lists tools every `ttlMs` of the last
    `tools/list` (clamped 30 s to 5 min) instead of using `subscriptions/listen`.
  - Tests: 38 in `fm-mcp` (probe outcomes table, fallback on 5 kinds of refusal, -32022 handling,
    `_meta` on every request, header test over a real HTTP server, a stateless stdio child).
    Existing handshake tests now answer the probe like a legacy server does.
  - Not done / unverified: nothing tried against a real 2026-07-28 or 2025-11-25 server; no
    `subscriptions/listen`; `cacheScope` ignored; tasks extension, MRTR beyond the error above,
    elicitation, auth changes not implemented; the era is probed again on every reconnect; the
    deprecated HTTP+SSE transport (2024-11-05) is still not supported, so such a server over HTTP
    fails to connect (stdio is fine). Spec details were read from modelcontextprotocol.io today.
- 2026-12-20 claude (second follow-up: the gaps the first follow-up listed): in `fm-mcp`.
  - Era cached: `McpClient::era()` + `connect_with(.., Setup{era, input, tasks, listen})`; `supervise`
    keeps the era from the last good connect, so a reconnect skips the `server/discover` probe (a
    legacy stdio server that never answers it no longer costs 10 s each time). A failed connect
    clears the hint, so the next try probes again. Era is per process, not persisted.
  - `subscriptions/listen`: `Setup.listen` (on for sources) opens one long request asking for
    `toolsListChanged`, re-sent after a graceful end, given up after 3 failures in a row (polling
    stays). Notifications now carry their params (`ServerNotification{method, params}`); the
    `notifications/subscriptions/acknowledged` one tells `McpClient::observe` whether the tool list
    is pushed, and then `refresh_interval` is the 5 min maximum instead of the ttl. Only
    `toolsListChanged` is asked for (no prompts/resources/task ids: nothing consumes them).
  - `cacheScope`: read from `tools/list` into `tools_cache_scope()` (`Public`/`Private`). Procyon
    caches per connection only, so nothing is shared and the value has no effect yet.
  - Multi round trip: `InputHandler` (+ `InputCapabilities`) answers `elicitation/create`,
    `sampling/createMessage`, `roots/list`; capabilities are declared only for what a handler can
    answer. `call_tool` repeats the call (new id) with `inputResponses` and an untouched
    `requestState`, up to 8 rounds; no handler or a declining one => tool error naming the method.
    `spawn_source_with_input` takes a handler. **No host implements `InputHandler` yet**: UI for
    elicitation/sampling is not built, so Procyon still answers every request for input with an
    error, now with the reason.
  - Tasks extension: declared in `clientCapabilities.extensions`; a `resultType:"task"` answer to
    `tools/call` is polled with `tasks/get` (server's `pollIntervalMs`, clamped 100 ms to 5 s;
    `ClientOptions.task_timeout`, default 30 min), `input_required` goes through the handler and
    `tasks/update`, `failed` becomes `McpError::Rpc`, `cancelled` a tool error. Dropping the call
    or timing out sends `tasks/cancel` (best effort). Task ids are not persisted, so a task that
    outlives the app is lost; `notifications/tasks` is not subscribed to.
  - Tests: 55 in `fm-mcp` (retry with state and answers, state-only retry, decline, 8-round cap,
    task done/failed/cancelled/input/drop/timeout, era hint with both eras, no probe on
    reconnect, subscription + acknowledgement, and a stdio child that pushes a tool list change).
- 2026-12-30 claude: closed the two open parts; this supersedes the "Deviations / not done" bullet
  of the first implementation note.
  - Setting: `mcpToolSearchThreshold` (the task's `mcp.tool_search_threshold`; settings are flat),
    default 40, 0 lists all, capped at 1000. A number field under Settings > Tool servers (MCP),
    8 locales. `PROCYON_TOOL_SEARCH_THRESHOLD` still overrides it for one run. Headless runs use
    the default.
  - Persistence: the conversation ledger saves the loaded names as `<conversation>.tools.json`
    beside the checkpoints at the end of each turn, reads them on first use, and deletes them
    with the conversation (30-day retention as for checkpoints). A turn whose future is dropped
    before it ends saves nothing from that turn.
  - Embedding match stays out (see Decisions).
  - Tests: setting default/bounds/old file (`fm-settings`), DTO round trip, ledger save, restart
    and forget, a chat turn that loads a tool and a second ledger that still has it in the
    prompt, the settings mapping and the field.
  - Not verified: the field was not looked at in a running app (browser or Tauri), and nothing
    was tried with real MCP servers.
