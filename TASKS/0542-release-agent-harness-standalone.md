# 0542 Release the agent harness as standalone crates

Status: done (published on crates.io; `sendril` is task 0543)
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
- 2026-12-21 claude: done without outside decisions: crate metadata (`repository`, `readme`,
  `keywords`, `categories`; `repository` joined `[workspace.package]`), per-crate `README.md` and
  `CHANGELOG.md` (0.x policy, MSRV = workspace `rust-version`), three examples that run
  (`fm-agent`: `custom_tool`, `replay_cassette`; `fm-llm`: `local_model`, which fails cleanly
  against a closed port, not run against a live model), `docs/agent-harness/` (overview, protocols,
  safety, writing a host), and `scripts/check-standalone-agent.mjs` plus a `standalone-agent` CI job:
  it copies the three crates into an empty workspace with only crates.io dependencies and runs
  `cargo test` and `cargo doc -D warnings` (passes locally, offline, 33 s warm). Also fixed two
  stale checks on the way: ADR 0013 lacked its Alternatives and Revisit sections and the ADR test
  did not list it.
  Open, and why: (1) names and crates.io reservation: a branding decision and an outward action, so
  the maintainer's; the crates keep `fm-*`. (2) `version =` pins on the path dependencies, which
  `cargo publish` needs: not added, because the release process bumps only
  `[workspace.package].version` and a stale pin would break the build; the release script must set
  both. (3) the reference CLI crate `procyon-agent`: `agent_host` and `headless.rs` sit inside
  `fm-application` with Procyon's providers, approvals and settings; extracting a host without them
  is its own task. (4) `cargo publish --dry-run` (needs 2). (5) benchmark results in the docs
  (needs 0474's measured runs). (6) "Procyon consumes the published crates": it already uses the
  same path crates.
- 2026-12-21 claude, review follow-up and decisions: (1) the name is **sendril** (the person
  checked TMview classes 9 and 42: clear): `sendril-agent`, `sendril-llm`, `sendril-mcp`, no
  umbrella crate for now; versions independent, starting at `0.1.0`. Reserving the names on
  crates.io is still the maintainer's action. (2) `local_model` lives in `crates/fm-llm/examples/`
  (Step 5 said `fm-agent/examples/`): `fm-agent` is layer 0 and cannot depend on `fm-llm`, so an
  example that talks to a model belongs to the crate that can; amended here. (3) The benchmark
  results exist now (`docs/evaluations/agent-bench-2026-12-21.md`, one local model) and the harness
  docs link them. (4) The work of this task was committed inside the unrelated 0506 commit
  (`1b312866`) through a shared git index; history is local and not rewritten.
  Still open: the reference CLI crate (needs `agent_host` and `headless` decoupled from
  `fm-application`), `cargo publish --dry-run`, the release script setting the path-dependency
  versions together with the workspace version, and publishing.
- 2026-12-21 claude: the rename is done: packages `sendril-agent`, `sendril-llm`, `sendril-mcp`
  (Rust paths `sendril_*`), each `version = "0.1.0"` of its own, workspace path dependencies carry
  `version = "0.1"`; the folders stay `crates/fm-*`. Updated: imports, the layering test in
  `fm-test-support`, `scripts/check-standalone-agent.mjs` (crate name and folder are separate now),
  CI comment, CLAUDE.md and docs, crate READMEs and CHANGELOGs. Task files before this one keep the
  old names as history. Not done: reserving the names on crates.io (the maintainer's action).
- 2026-12-21 claude: the reference CLI of Step 4 is its own task now: 0543 (`packaging/sendril`,
  binary `sendril`, depends only on the published harness crates). Slice 1 is built and in the
  standalone check; MCP, a command sandbox, sessions and the TUI remain open there.
- 2026-12-22 claude: published by the maintainer: `sendril-agent` 0.1.2, `sendril-llm` 0.1.0,
  `sendril-mcp` 0.1.0, `sendril` 0.1.0. Library READMEs written out; `fm-mcp` got an example.
- 2026-12-22 claude: the release-script item is obsolete and closed: the crates version on their own
  (decision of 2026-12-21), so the workspace release never changes them. A path dependency whose
  `version` no longer matches its crate fails to resolve, so a forgotten bump cannot go unnoticed.
