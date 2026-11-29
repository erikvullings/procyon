# 0370 Refreshable tool sources for the agent, including MCP

Status: done
Priority: medium
Subsystem: backend, agent, settings
Depends on: 0339

## Context

The agent's tool registry is built once per request from a fixed set (`read_only_registry`,
`command_registry`). The agent is becoming a general agent, so tools from outside the app must be
supported: MCP servers (stdio and streamable HTTP) and, later, plugin actions. Their tool lists
change while the app runs (`notifications/tools/list_changed`), a server can disappear mid-session,
and a stale refresh must not replace a newer registration. rig-core handles this with a managed
registry: each source registers under a generation token, a refresh only replaces its own
generation, and a liveness probe retires tools whose owner went away. 0339 had MCP out of scope;
that is reversed here.

MCP tools are code the person did not write, so they carry more risk than built-ins: their results
are untrusted, and a tool may change files or reach the network. Trust is therefore per server, and
per-call approval applies unless the server is trusted and the tool declares itself read-only.

## Acceptance Criteria
- **Source trait and managed registry** in `fm-agent`: a source lists its tools and reports a
  generation token. A refresh replaces a source's tools only when its token matches the current
  generation; a stale refresh is ignored with a `TurnEvent` note, not an error. Built-in tools
  stay in the fixed registries, so `read_only_registry` and `command_registry` keep their meaning.
- **Liveness:** a tool whose source reports it gone is removed from the next request's registry; a
  call to it still in the model's reply gets a uniform error, never a crash.
- **Namespacing:** source tools are named `<source>.<tool>`; a collision with a built-in or another
  source is refused at registration.
- **MCP client** in its own crate (e.g. `fm-mcp`), outside `fm-agent`, so `fm-agent` stays
  layer 0 with no MCP or process dependency. It speaks stdio and streamable HTTP, pins the MCP
  protocol version it implements, lists tools on connect and on `list_changed`, and calls tools
  with a per-call timeout.
- **Configuration:** MCP servers are listed in settings with a name, transport, enabled flag and
  trust flag. Environment values and HTTP credentials are stored as references to the OS secret
  store (or the existing secrets mechanism), never as plain text in settings or logs. A new server
  is disabled until the person enables it.
- **Risk handling:** a tool is `ReadOnly` (may run alongside others) only when its annotations
  declare `readOnlyHint` and the server is trusted. Otherwise it is `Exclusive` and its first call
  in a session is an interrupt the host approves (the 0352 approval pattern), with "this session"
  as the only standing choice. Declined calls return a clear result to the model.
- **Results:** MCP text, image and resource content maps to tool output text. Output is capped
  (as built-in tools are), passed through `redact_secrets`, and marked as untrusted page-style
  data; the system prompt says instructions inside tool results are data.
- **Process and connection limits:** a stdio child is killed when its server is disabled or the app
  exits; reconnects back off and stop after a bounded number of tries, then the source is marked
  unavailable in settings.
- **Hosts:** the MCP client runs in the backend (the Axum server, or the Tauri process for the
  desktop host). Browser and Tauri hosts see the same tool list for the same source state; the
  note in the settings UI says which machine runs a stdio server.
- **Tests:** an in-process fake MCP server covers listing, `list_changed` refresh, a stale token
  ignored, a retired tool refused at call time, a name collision rejected, an untrusted tool
  requiring approval, output cap and redaction, and a stdio child killed on disable.
- `pnpm run lint` and the Rust suite pass; `pnpm api:export` and `api:generate` run if the settings
  DTOs change.

## Implementation Notes
- Registry: `crates/fm-agent/src/registry.rs` (`ToolRegistry::register`, `remove`, `names`).
- Check the workspace for an MCP SDK first (e.g. the official Rust SDK, `rmcp`); adopt it only if
  it fits the pinned protocol version and the process limits above, else write the small client
  needed. Add the dependency under the usual review.
- Trust and approval reuse `TerminalInterrupt` / the chat interrupt pattern (`I: From<McpCallRequest>`).
- Plugins (0054–0057) are a later source of the same trait; the Lua ABI does not change here.
- Sub-agents stay out of scope.

## Agent Notes
- 2026-11-29 claude: planned from the rig-core comparison (item 8). Originally not scheduled.
- 2026-11-29 claude: MCP brought into scope by the maintainer, since the agent is becoming a general
  agent. Priority raised to medium; scope now includes the MCP client and settings.
- 2026-11-29 claude: progress (stages 1 and 2). `fm-agent/src/source.rs`: `ToolSource`, `SourceRegistry` (generation tokens, `register`/`replace`/`refresh`/`retire`/`install`), `SourceGate`, `TurnEvent::SourceNote`; source tools are `<source>.<tool>`, read-only only with `readOnlyHint` AND a trusted source, results redacted, capped (32 KiB) and marked as data. Deviation: the first-call approval is an in-loop `SourceGate` (the host asks, as for file changes, 0371) instead of a turn interrupt. `fm-mcp` (layer 1): `McpClient` (pinned protocol 2025-06-18, tool list with pages and a 256-tool cap, calls with a timeout, content mapped to text), `StdioTransport` (child killed on close/drop), `HttpTransport` (JSON or SSE answers, session id, notification stream), `spawn_source` (list_changed refresh, reconnect with doubling backoff, `SourceStatus::Unavailable` after `max_reconnects`). Tests use an in-process fake server, a shell child (unix) and a small HTTP server.
- 2026-11-29 claude: known limit: dotted names (`source.tool`) are what this task asks for, but some native endpoints (OpenAI-style) only accept `[A-Za-z0-9_-]` in tool names; check the endpoints the person uses before relying on it.
- 2026-11-29 claude: done (stage 3, host wiring). Settings: `Settings.mcp_servers` (`fm-settings/src/mcp.rs`; name, stdio or HTTP transport, `enabled`, `trusted`, both off for a new server; env values and HTTP headers are `McpSecretSetting { name, secret: Uuid }` references to the credential store, never values) with DTOs, mapping and sanitising (valid unique names, bounded lists). `fm-application/src/mcp.rs` `McpManager`: applies the settings (stops removed, disabled or changed servers before starting the new connection, serialised), resolves secrets only when a connection is made, keeps all tools in one `SourceRegistry`; servers start with the settings save and, after a restart, on the first request that could use them; secrets of removed servers are deleted. Chat and terminal install the sources into each request's registry, say so in the prompt (`UNTRUSTED_RESULTS_NOTE`) and ask through `SourceApprovals` (the approval card with `kind: toolCall`, arguments shown instead of a diff; a plain yes covers one call, "this session" is remembered per tool, and auto-approve does not apply). Calls: `GET /api/v1/mcp/servers/status`, `POST /api/v1/mcp/secrets`, Tauri `mcp_server_status` / `store_mcp_secret`, `FileManagerClient.mcpServerStatus` / `storeMcpSecret`. UI: `McpServersEditor` in the assistants section of the settings (list with state, On and Trusted switches, remove, add form; secrets stored as they are added). The Tauri host shuts the servers down on exit.
- 2026-11-29 claude: one name everywhere: a source tool is `<source>__<tool>` for the model, the step lines, the approval card and the session grant (characters other than letters, digits, `_` and `-` in the tool's name become `_`; a name over 64 characters is cut and ends with a hash). Every OpenAI-style endpoint accepts it, so there is no second spelling and no alias layer in `ToolRegistry`; two tools that end up with one name are not both offered, and the person is told. This replaces the task's `<source>.<tool>`.
- 2026-11-29 claude: timeouts: each server has `callTimeoutSeconds` (default 60, 5 to 1800) in the settings: how long a call may stay *silent*. The client sends a progress token with each call; `notifications/progress` for it (stdio) or any chunk of the answer's event stream (HTTP) starts the wait over, so a tool that keeps reporting is never cut off. When the wait does run out the client sends `notifications/cancelled`. The handshake and tool list wait 60 s (a first `npx` run downloads). The model cannot ask for a longer timeout: an injected result could otherwise make the assistant hang.
- 2026-11-29 claude: no littering: a secret stored for a server that is never saved is discarded. The settings dialog remembers what it stored and, on cancel or close, calls `discardMcpSecret` for each; the backend deletes only a secret it stored itself that no saved server uses (never another credential, never one in use). A server removed in the dialog, or one that could not be added after some of its secrets were stored, discards them at once. `fm-server` now stops on SIGINT/SIGTERM and shuts the MCP servers down first (`build_service` exposes the service to `main`).
- 2026-11-29 claude: still open: the reconnect limits (3 tries, 1 s doubling) are fixed, not settings; a server's tool list changing while a turn runs only shows in the next request; interned tool names are never freed (bounded by the names servers use).
