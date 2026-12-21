# agentkit compared with the Procyon harness

2026-12-21. Read from crates.io (`cargo info`, downloaded sources of `agentkit` 0.14.0,
`agentkit-loop` 0.11.3, `agentkit-tools-derive` 0.10.5, `agentkit-runtime` 0.1.1) and nothing else.
Not run, not benchmarked.

## Two unrelated projects share the prefix

`agentkit`, `agentkit-loop`, `agentkit-mcp` and the providers come from
`github.com/danielkov/agentkit` (MIT, MSRV 1.92, 42+ crates, versions 0.10 to 0.14).
`agentkit-runtime`, `-runtime-store` and `-runtime-host` come from `github.com/Cyinx/agentkit-rs`
(Apache-2.0, MSRV 1.88, 0.1.x). Either way the `agentkit-*` namespace is taken; use neither.

## Same scope, different seams

| Concern | agentkit (danielkov) | Procyon |
| --- | --- | --- |
| Loop | pull-driven `LoopDriver::next()` yields `LoopStep::Finished` or an `Interrupt` (approval, awaiting input) the host resolves | `run_turn` with host-defined interrupts `I` |
| Model | `ModelAdapter`; one crate per provider (Anthropic, Gemini, OpenAI, Ollama, vLLM, Groq, Mistral, Cerebras, Baseten, OpenRouter) over a shared `adapter-completions` base | `fm-llm` with `WireProtocol` (5) and presets |
| Tools | `Tool`, `ToolRegistry`, `ToolSource` federation, `#[tool]` attribute macro (fn or impl block, `read_only`), `tool-fs`, `tool-shell`, `tool-skills` | `ToolRegistry<I>`, `schemars`-derived schemas, packs |
| Permissions | `PermissionChecker` / `PermissionPolicy` | `Policy` (mode + allow/ask/deny), footprints, OS sandbox |
| Context | `compaction`, `context` (AGENTS.md), skills, plugins | compaction, instructions, skills, lessons, notes |
| Protocols | `mcp` (stdio + Streamable HTTP), `acp` (editor hosts) | `fm-mcp` (2024-11 to 2026-07 specs) |
| Observability | `reporting` observers, `otel` GenAI attributes, prompt-cache requests | trajectory events, cassettes, `ReplayHost` |
| Packaging | umbrella `agentkit` with feature-gated modules + small crates | three crates, no umbrella |

Procyon has no equivalent of: `run_code`, lessons, cassette replay, OS sandbox, or the benchmark. agentkit has
no equivalent of: ZSTD-free, our policy footprints, or the MCP 2026 features we ship (not verified; their
`mcp` crate was not read).

## Integrate or borrow?

**Do not integrate.** Their loop owns `Item`/`Part` types, a task manager and permission traits; ours owns
the conversation model, `Policy`, interrupts `I`, cassettes and sandbox. Swapping the core would rewrite
`fm-agent`, `agent_host` and 500+ tests, and Procyon's guarantees (policy decided before every call,
replayable turns) would depend on a 0.x third party that breaks on minors. Their `provider-*` crates
could in principle sit under `fm-llm`, but they speak their own `Item` model, so that needs an adapter
per provider and loses our wire fixtures.

**Borrow these** (each is a candidate task, none started):

1. **Umbrella crate with feature-gated modules** and provider features instead of provider crates:
   `procyon-agent` re-exporting llm/mcp; `procyon-llm` features `anthropic`, `responses`, `gemini`.
2. **`#[tool]` attribute macro** over `schemars`: shrinks `custom_tool.rs`; costs a proc-macro crate.
3. **Pull-driven loop** (`next()` returns a step): easier for hosts than callbacks; compare with `run_turn`.
4. **ACP** (Agent Client Protocol) so editors can host the harness: a possible new crate.
5. **OpenTelemetry GenAI attributes** behind an `otel` feature: trajectory events could map to them.
6. **Prompt-cache request** in the session config (automatic, retention short/long): check whether the
   Anthropic wire sends `cache_control` (0466 did not).
7. **Sans-I/O core** (Cyinx runtime): deterministic and replayable by construction; a lens for `fm-agent`'s
   I/O seams (`CommandRunner`, stores), not a dependency.

## Publishing consequence

Name: `procyon-agent` / `procyon-llm` / `procyon-mcp`, umbrella `procyon-agent`. Versions: independent,
start at 0.1.0; their churn (0.10 to 0.14) shows minors are breaking in practice.
