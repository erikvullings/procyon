# fm-agent compared with MiniMax Code and gptme (2026-12-19)

A design-level review of `crates/fm-agent` (plus `fm-llm` and `fm-application/src/agent`) against
[minimax-ai/minimax-code](https://github.com/minimax-ai/minimax-code) (v0.8.5, TypeScript, built on
pi-mono) and [gptme/gptme](https://github.com/gptme/gptme) (Python). No model was run: the
performance statements are about structure (tokens re-sent, round trips, cache reuse), not measured
numbers. Task 0474 adds the measured comparison.

Findings became tasks 0463–0476 (agent), 0477–0486 (JSONL/SKOS analysis) and 0487–0490 (general).

## Where fm-agent is already strong

- **Layering and testability.** Layer 0, no `fm-*` dependencies, enforced by
  `fm-test-support/src/architecture.rs`. Cassettes (record/replay), ATIF trajectories, 345+ unit
  tests. Neither reference has a harness core this cleanly separated from its host.
- **Safety model.** One Rust command classifier (`command_effects`, 0429) used by policy, rule
  proposals and headless runs; permission modes with allow/ask/deny rules; footprint-based
  conflict detection so concurrent calls never touch the same path; secret redaction; credential
  folders refused. Comparable to MiniMax's tool policy, stronger than gptme's allowlist.
- **Robustness for weak models.** Text protocol fallback with tolerant parsing, JSON repair,
  "did you mean" for unknown tools, repeated-call detection, structured final answers with
  re-prompts, lessons learned from recoveries (0410). gptme has similar ideas (stuck detection,
  lessons); MiniMax has a reply loop guard.
- **Checkpoints and rewind**, plan board, plan mode, sub-agents, hooks, skills, notes, MCP client.

## Gaps, by impact

| Area | fm-agent today | MiniMax Code | gptme | Task |
|---|---|---|---|---|
| Native tool calls | Re-serialised as `TOOL {..}` text lines by `fm-llm`, then re-parsed; any `TOOL` line the model writes in prose also runs; reasoning not replayed | Structured messages end to end | Structured `@tool(call_id)` uses, reasoning handled per provider | 0463 |
| Retries | None in `fm-llm`; a 429/5xx or dropped stream ends the turn; `ReplyCutOff` is a hard failure | Unified retry budget, honours `Retry-After`, resumes broken streams, retries output-budget exhaustion | `retry_policy`, `circuit_breaker`, `recovery` | 0464 |
| Prompt cache reuse | System prompt changes per request (skills ranked by the request's words); `fit_messages` drops from the front inside a turn, so the prefix changes every step once over budget | Cache-friendly compaction and BYOK cache-prefix reuse | `apply_cache_control` for Anthropic | 0465 |
| Providers | OpenAI-compatible chat + Ollama | Anthropic Messages, OpenAI Completions, OpenAI Responses, Gemini; key rotation | Anthropic, OpenAI, OpenRouter, local, more | 0466 |
| Long turns | Compaction only before a request; inside a 24-step turn old results are silently dropped | Token-budgeted auto-compaction that keeps commands and dead ends | `autocompact` with scoring | 0467 |
| Latency | Tools start after the whole reply streamed | — | `break_on_tooluse`: stops generation at a complete tool use | 0468 |
| Round trips | One reply ⇒ up to 8 calls, results all go back into context | `run_code` (QuickJS) batches tool calls and filters output before it reaches the context; reported 57 % fewer tokens than Claude Code at equal quality | — | 0469 |
| Large tool catalogues | All MCP tools in every prompt; one pinned MCP protocol version | `tool_search` above 64 tools | MCP adapter | 0470 |
| "Keep going" | Multilingual phrase list (`PROMISES`) | Goal mode with token budgets | `complete` tool and stuck detection | 0471 |
| Tool set | No web search, no patch, no "ask the person", text-only tool results | web, browser, ask-user, media | browser, patch, clarify, vision, python kernel, tmux | 0472 |
| Isolation | `exec` gated by policy, no OS sandbox | Native OS sandbox (sandbox-runtime) | Optional sandbox | 0476 |

## Notes on structure

- Several `TurnHost` implementations (`ChatTurn`, `TerminalTurn`, headless, sub-agent `Nested`)
  repeat usage, compaction and fitting logic that 0381 meant to unify (0473).
- The public API re-exports about 250 items, including many tuning constants (`MAX_*`,
  `DEFAULT_*`); tuning belongs in option structs (0475).
- `terminal_assist/mod.rs` (3.6k lines) and `chat.rs` (2.7k) are the largest agent files.
