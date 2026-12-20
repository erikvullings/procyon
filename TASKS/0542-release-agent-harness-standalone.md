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

## Start here
- Crates: `crates/fm-agent`, `crates/fm-llm`, `crates/fm-mcp` (their `Cargo.toml` and `lib.rs`).
- Reference host material: `crates/fm-application/src/agent/agent_host/`,
  `crates/fm-application/src/agent/headless.rs`, `apps/fm-cli/src/main.rs`.
- Licence: `LICENSE` in the repo root (check it exists and which licence it is before starting).

## Steps
Do not start until the dependencies listed above are `done`.
1. Decide names; check availability on crates.io (`cargo search <name>`); record in Agent Notes.
2. Make each crate's `Cargo.toml` publishable: `description`, `license`, `repository`, `readme`,
   `keywords`, `categories`, `rust-version`; replace `workspace = true` dependency versions with
   explicit versions where crates.io needs them; remove path-only dependencies on unpublished crates.
3. CI job `standalone-agent`: copy the three crates into a temp workspace with only crates.io
   dependencies and run `cargo test` + `cargo doc`.
4. Reference CLI crate `crates/procyon-agent-cli` (binary `procyon-agent`): `run "<task>" --model
   <name> --base-url <url> [--workspace DIR] [--mcp CONFIG] [--permission-mode MODE]`; uses the file
   tools, exec with sandbox (0476), skills and `AGENTS.md`. Code moved from `headless.rs`, with
   Procyon-only parts behind traits.
5. Examples in `crates/fm-agent/examples/`: `custom_tool.rs`, `local_model.rs` (Ollama/llama.cpp
   base URL), `replay_cassette.rs`. Each runs with `cargo run --example`.
6. Docs `docs/agent-harness/`: protocols (text vs native), safety model, writing a host,
   benchmark results from 0474.
7. `CHANGELOG.md` per crate, semver policy (0.x), MSRV = the pinned toolchain.
8. Procyon uses the same crates (path dependencies with `publish = true`), so they never diverge.
9. Dry run: `cargo publish --dry-run -p <crate>` for each, in dependency order.

## Verify
- The `standalone-agent` CI job passes; examples run; `cargo publish --dry-run` succeeds for each
  crate; `pnpm run lint`.

## Out of scope
- Publishing (the maintainer runs `cargo publish`). Marketing.

## Agent Notes
- 2026-12-20 claude: drafted from the harness discussion. Estimated 2–4 weeks after the listed
  tasks, mostly the reference host and documentation.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
