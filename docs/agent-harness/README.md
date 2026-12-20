# The agent harness

`fm-agent`, `fm-llm` and `fm-mcp` are the embeddable part of Procyon's assistant: a turn loop that
works with native tool calls and with prompt-described tools, a permission and safety model, and
testing aids that need no model. They have no dependency on Axum, Tauri or the rest of the app.

| Crate | Layer | What it is |
|---|---|---|
| `fm-agent` | 0 (no workspace dependencies) | Tools, registry, turn loop, conversation, permissions, command classifier, skills, compaction, lessons, cassettes, trajectories |
| `fm-llm` | 1 | Provider-neutral requests and streaming over OpenAI-compatible chat, Ollama, Anthropic Messages, OpenAI Responses and Gemini; retries; thinking negotiation |
| `fm-mcp` | 1 | MCP client (stdio and streamable HTTP; versions 2024-11-05 to 2026-07-28) that offers a server's tools to the harness |

- [protocols.md](protocols.md): text protocol versus native tool calls, and how a reply is parsed.
- [safety.md](safety.md): what runs unasked, what is checked before a call, what is never trusted.
- [writing-a-host.md](writing-a-host.md): the traits to implement and the order to wire them.

Runnable examples: `cargo run -p fm-agent --example custom_tool`, `cargo run -p fm-agent --example
replay_cassette`, `cargo run -p fm-llm --example local_model -- "question"`.

Measured comparison with other harnesses: the benchmark in [`fixtures/agent-bench`](../../fixtures/agent-bench)
(task 0474) has tasks, a runner and a report generator; the measured results are not published yet
because they need a hosted and a local model.

## Status

Pre-1.0. The crates are workspace members with the Procyon version; the public API follows
[task 0475](../../TASKS/0475-fm-agent-public-api-hygiene.md) (root = harness core, larger parts in
public modules). Publishing to crates.io is a maintainer decision (names are not reserved).
