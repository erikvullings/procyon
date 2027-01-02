# The agent harness

`sendril-agent`, `sendril-llm` and `sendril-mcp` are the embeddable part of Procyon's assistant: a turn loop that
works with native tool calls and with prompt-described tools, a permission and safety model, and
testing aids that need no model. They have no dependency on Axum, Tauri or the rest of the app.

| Crate | Layer | What it is |
|---|---|---|
| `sendril-agent` | 0 (no workspace dependencies) | Tools, registry, turn loop, conversation, permissions, command classifier, skills, compaction, lessons, cassettes, trajectories |
| `sendril-llm` | 1 | Provider-neutral requests and streaming over OpenAI-compatible chat, Ollama, Anthropic Messages, OpenAI Responses and Gemini; retries; thinking negotiation |
| `sendril-mcp` | 1 | MCP client (stdio and streamable HTTP; versions 2024-11-05 to 2026-07-28) that offers a server's tools to the harness |
| `sendril-research` | 1 | Research records: collected web, video and channel content as JSON Lines in folders that can be updated (task 0574) |

- [protocols.md](protocols.md): text protocol versus native tool calls, and how a reply is parsed.
- [safety.md](safety.md): what runs unasked, what is checked before a call, what is never trusted.
- [writing-a-host.md](writing-a-host.md): the traits to implement and the order to wire them.
- [`packaging/sendril`](../../packaging/sendril/README.md): `sendril`, a command-line coding agent that
  is a complete small host (local-disk file tools, file changes with diff approval, `exec` behind the
  policy, skills, `AGENTS.md`, trajectories) built on the three crates alone: the
  worked example of this page's host (task 0543: sandboxed commands, history compaction, MCP, web, sub-agents).

Runnable examples: `cargo run -p sendril-agent --example custom_tool`, `cargo run -p sendril-agent --example
replay_cassette`, `cargo run -p sendril-llm --example local_model -- "question"`.

Measured comparison with other harnesses: the benchmark in [`fixtures/agent-bench`](../../fixtures/agent-bench)
(task 0474) has tasks, a runner and a report generator. The first measured baseline (one local 14B
model, 10 of 22 tasks, one run each, so about ±15 points of noise) is in
[`docs/evaluations/agent-bench-2026-12-21.md`](../evaluations/agent-bench-2026-12-21.md), together
with the `run_code` comparison; a hosted model and a ~30B local one are still to be measured. How
Procyon's harness compares in scope with another Rust agent kit is in
[`docs/evaluations/agentkit-comparison.md`](../evaluations/agentkit-comparison.md).

## Environment switches of the Procyon host

These belong to the host in `fm-application`, not to the crates; the settings page is the normal
way, the variables are for headless runs and one-off overrides.

| Variable | Effect |
|---|---|
| `PROCYON_RUN_CODE` | `1`/`on`/`true` or `0`/`off`/`false` overrides the `runCode` setting for the run; anything else leaves the setting in charge |
| `PROCYON_SEARXNG_URL` | SearXNG address for `web_search` when the `webSearchUrl` setting is empty |
| `PROCYON_COMMAND_SANDBOX` | `off` runs commands unsandboxed even where a mechanism exists |
| `PROCYON_TOOL_SEARCH_THRESHOLD` | number of MCP tools above which they hide behind `tool_search`, overriding the `mcpToolSearchThreshold` setting (default 40; `0` turns hiding off) |
| `PROCYON_LLM_ALLOW_LOOPBACK` | lets a shared server contact model endpoints on its own loopback (single-user servers only) |

## Status

Pre-1.0, named **sendril**. Each crate has its own version, starting at `0.1.0` (not the Procyon
version); the folders keep their old names (`crates/fm-agent`, `crates/fm-llm`, `crates/fm-mcp`); the public API follows
[task 0475](../../TASKS/0475-fm-agent-public-api-hygiene.md) (root = harness core, larger parts in
public modules). All three and the `sendril` CLI are on crates.io.
