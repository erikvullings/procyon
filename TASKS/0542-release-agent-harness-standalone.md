# 0542 Release the agent harness as standalone crates

Status: open
Priority: low
Subsystem: agent, llm, mcp, docs, release
Depends on: 0463, 0464, 0465, 0466, 0467, 0468, 0470, 0473, 0474, 0475, 0476

## Context
`fm-agent` is layer 0 with no workspace dependencies (enforced by `fm-test-support`), with typed
tools (`schemars`), a provider-neutral conversation, host traits (`TurnHost`, `CommandRunner`,
`SkillStore`), permissions and a command classifier, footprint-aware concurrency, cassettes and ATIF
trajectories, and lessons. `fm-llm` and `fm-mcp` are separate crates. Together they could be an
**embeddable Rust agent harness** that works well with local and weaker models. Agent CLIs are a
crowded field; an embeddable library with this safety model, reproducible testing and local-model
robustness is a gap.

## Acceptance Criteria
- Release set chosen and named (e.g. `procyon-agent`, `procyon-agent-llm`, `procyon-agent-mcp`, or a
  new brand), crate names reserved on crates.io.
- The crates build and test on their own outside the workspace (a CI job that copies them into an
  empty workspace with only crates.io dependencies).
- A **reference host**: a small CLI (`procyon-agent run "task" --model …`) taken from `agent_host`
  and `fm-cli` headless, with file tools, `exec` behind the policy and sandbox (0476), MCP servers,
  skills and `AGENTS.md`.
- Public API per 0475; crate docs with three examples: embed in an app with a custom tool, run
  headless with a local model (llama.cpp/Ollama), replay a cassette in a test.
- `docs/agent-harness/` explains the text vs native protocol, the safety model, and how to write a
  host; the 0474 benchmark results are published with it.
- Licence checked for every included file and dependency; `CHANGELOG.md`, semver policy (0.x until
  the API settles), MSRV stated.
- Procyon consumes the published crates (or the same path crates with `publish = true`) so the two
  never diverge.

## Agent Notes
- 2026-12-20 claude: drafted from the harness discussion. Estimated 2–4 weeks after the listed
  tasks, mostly the reference host and documentation.
