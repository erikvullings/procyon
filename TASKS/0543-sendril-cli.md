# 0543 The `sendril` command-line coding agent

Status: open (slice 1 in progress: `sendril run`)
Priority: medium
Subsystem: agent, cli, release
Depends on: 0542 (crates published; names reserved)

## Context
Step 4 of 0542 asked for a reference CLI. `sendril` 0.0.1 is a placeholder on crates.io
(`packaging/sendril/`). This task builds the real thing: a lean local-disk host over the published
`sendril-agent`, `sendril-llm` and `sendril-mcp` crates, usable on its own and as the harness the
benchmark (0474) runs next to gptme and MiniMax Code.

Hard rule: the CLI depends **only** on those three crates (`version = "0.1"` plus a development
`path`), never on `fm-application` or any Procyon crate. It stays its own workspace
(`[workspace]` in its manifest) so it never shifts the Procyon lockfile. Procyon's own host
(`crates/fm-application/src/agent/agent_host/`, `headless.rs`, `apps/fm-cli/src/agent.rs`) is the
reference for behaviour and flags; nothing is imported from it.

## Commands
```text
sendril run "<task>" [flags]     one turn, no questions asked, exit code says how it ended
sendril --version | --help
```
Later: `sendril chat` (REPL), `sendril resume`, `sendril config`.

### Flags of `run`
| Flag | Meaning |
|---|---|
| `--base-url URL` | OpenAI-compatible endpoint, with or without `/v1` |
| `--model NAME` | model to ask |
| `--api-key-env VAR` | environment variable holding the key (never printed, never written) |
| `--native-tools` / `--text-tools` | tool calls as native tool specs, or described in the prompt (default `--text-tools`) |
| `--profile NAME` | a `[profiles.NAME]` table of the config file |
| `--workspace DIR` | the folder the agent works in (default: the current folder) |
| `--allow-edits` | offer `write_file`, `edit_file`, `multi_edit`, `apply_patch` |
| `--allow-exec` | offer `exec`, `process_output`, `process_stop` |
| `--auto-approve` | answer every approval with yes |
| `--max-steps N` | most model calls with tool calls; **default none** |
| `--timeout S` | wall-clock limit of the whole run |
| `--json` | print one JSON report on stdout instead of the streamed answer |
| `--trajectory FILE` | write the run as JSON lines (the harness's `TrajectoryRecorder`) |
| `--atif FILE` | write Harbor ATIF v1.8 |

### Config
`~/.config/sendril/config.toml` (`$XDG_CONFIG_HOME`, `%APPDATA%` on Windows; `SENDRIL_CONFIG`
overrides), all keys optional:
```toml
base_url = "http://127.0.0.1:11434/v1"
model = "qwen3:14b"
api_key_env = "OPENAI_API_KEY"
native_tools = false
timeout = 900            # seconds, whole run
default_profile = "omlx"

[profiles.omlx]
base_url = "http://127.0.0.1:8001/v1"
model = "Muse-Glimmer-30B-oQ4e"
native_tools = true
```
Precedence: flag > environment (`SENDRIL_BASE_URL`, `SENDRIL_MODEL`, `SENDRIL_API_KEY_ENV`,
`SENDRIL_NATIVE_TOOLS`) > chosen profile > top-level keys. The file never holds a key, only the name
of the variable.

## Permission model
Maps onto `sendril_agent::Policy`/`PermissionMode`; nothing is invented here.
- **Default: read-only.** Only `list_dir`, `read_file`, `grep`, `glob`, `read_skill*`. The edit and
  exec tools are not offered (hidden/unregistered), the policy is `Plan`.
- `--allow-edits` and/or `--allow-exec` offer those tools. Policy `Ask`: each change/command goes to
  the person. On a terminal (stdin **and** stderr are TTYs) the prompt is on stderr, answer from
  stdin (`y`/`n`; `a` = yes to all edits for the run). Without a terminal and without
  `--auto-approve` the approval is declined and the model is told so; a run never hangs.
- `--auto-approve` → policy `Auto`, but only for the tool groups the allow flags offered.
- Files: confined to the workspace (relative paths only, `..` and absolute paths refused, symlinks
  resolved and re-checked, so a link out of the workspace is refused); names that look like secrets
  (`.env`, keys, `.git-credentials`…) and credential folders are never read, searched or written
  (`sendril_agent::paths`).
- **No OS sandbox yet** (task 0476 lives in Procyon's host). `--allow-exec` runs `sh -c` /
  `cmd /C` with the person's own rights in the workspace. `--help`, the README and the first stderr
  line of a run with `--allow-exec` say so. `exec` timeouts and output bounds apply.
- Interrupt type is `Infallible`: no interactive interrupts (ask_person, plan) in slice 1.

## Module layout (`packaging/sendril/src`)
| Module | Holds |
|---|---|
| `main.rs` | clap entry, exit codes |
| `cli.rs` | `Cli`, `Command`, `RunArgs` (clap derive) and their conversion to `RunSettings` |
| `config.rs` | `ConfigFile` (serde/toml), `Settings` resolution (flags/env/profile), `ConfigError` |
| `endpoint.rs` | URL normalisation, `LlmProbeRequest` construction, key from env |
| `model.rs` | `EndpointHost: TurnHost` over `ReqwestLlmProbeTransport`, reasoning-only fallback, retry notices |
| `workspace.rs` | `Workspace` path confinement (the one place that resolves a model-supplied path) |
| `files.rs` | `LocalFiles: FileTools` |
| `changes.rs` | `LocalChanges: FileChanges` (edit, create, replace, delete, multi-edit), diff + approval |
| `approval.rs` | `Approver` (`Terminal`, `Auto`, `Decline`), `PermissionGate` for `exec` |
| `commands.rs` | `LocalCommands: CommandRunner` (timeout, bounded output, background table) |
| `session.rs` | registry, `ToolContext`, instructions (`AGENTS.md`/`CLAUDE.md`), skills, `run_turn`, events |
| `report.rs` | `RunReport` (the `--json` object), exit status mapping, trajectory files |
| `error.rs` | `CliError` (thiserror) |

Strong types: `Workspace` and `WorkspacePath` (never `&str` paths past `workspace.rs`), `Approval`
decision enum, `ExitStatus` enum. `anyhow` is not used; `main` maps `CliError` to a message and a
code.

## Output and exit codes
Streamed answer on stdout (the loop's `Line` events; tool-call lines never appear); step lines
(`TurnEvent::Step`), approvals, usage on stderr. `--json`: stdout holds exactly one object, the same
shape as `fm-cli agent --json` (`ok, answer, steps, changes, usage{input,output,cached}, wall_ms,
error`), so the benchmark's `parseFmCli` reads it. Exit codes: 0 answered, 1 the turn did not end in
an answer (limit, loop, cancelled, empty), 2 usage/config error, 3 model endpoint failed.

A model that writes everything into `reasoning_content` (oMLX Muse-Glimmer): an empty reply with
reasoning is read as the reply (as Procyon's `llm_profiles` does), so the text protocol still finds
its `TOOL` lines.

## Sessions and trajectory
Slice 1: one run, in memory. `--trajectory` writes JSONL, `--atif` ATIF. No saved sessions. Deferred:
`~/.local/state/sendril/sessions/<id>.jsonl`, `sendril resume`.

## Deferred (not in slice 1)
- MCP servers (`--mcp CONFIG`; `sendril-mcp` is a dependency-ready crate, wiring is a follow-up).
- OS sandbox for `exec` (0476's mechanism is Procyon-internal; extracting it is its own task).
- Sub-agents (`task`), plan mode / `exit_plan_mode`, `ask_person`, `todo` UI.
- TUI, interactive `chat`, resume, compaction through a side model (the host has no `compact`;
  conversations are bounded by `fit_messages`-style dropping only if added).
- `web_fetch`/`web_search` (`--allow-web`), `summarize_file`, image reads, notes.
- Lessons, hooks, cassette record/replay flags (the library has them; the CLI does not expose them).
- Anthropic/Gemini/Responses wire protocols (`sendril-llm` has them; flags `--protocol` later).

## Test plan
Unit and integration tests in the crate, no network, no hardcoded Unix paths (tempdirs; Windows
must pass):
- `workspace`: relative ok, `..` escape, absolute path, symlink to outside (Unix-only test), secret
  names, credential folders.
- `files`: list/read/grep/glob over a tempdir, offset paging, binary refusal.
- `changes`: edit applies on approval; declined leaves the file; `Decline` approver; stale-file
  check; create refuses to overwrite; secret path refused; delete; diff text in the prompt.
- `approval`: `Auto`/`Decline` deciders; terminal prompt parsing (`y`, `n`, `a`, empty = no) over
  in-memory readers.
- `commands`: echo runs, non-zero exit reported, timeout kills, output bound (Unix-gated where the
  shell differs).
- `config`/`cli`: flag parsing, precedence, profile selection, missing model/base-url errors.
- `session`: a scripted `TurnHost` (no model) drives `run_turn` over a tempdir: read-only run
  cannot edit; `--allow-edits --auto-approve` edits; declined approval reaches the model; the
  trajectory file is written; the `--json` report shape.
- `model`: reasoning-only reply fallback against a fake `LlmProbeTransport`.
- CI: `scripts/check-standalone-agent.mjs` builds and tests the CLI in the temp workspace with
  crates.io-only dependencies (path dependencies rewritten to the copied crates); the node tests of
  that script cover the manifest rewriting.
- Smoke: 2–3 tasks of `fixtures/agent-bench` against a local endpoint; the benchmark gains a
  `sendril` harness (`scripts/agent-bench/lib.mjs`).

## Verify
`cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` and `cargo test` inside
`packaging/sendril`; `node scripts/check-standalone-agent.mjs`; `node --test
scripts/check-standalone-agent.test.mjs`.

## Out of scope
Publishing (`cargo publish`, version bump beyond `0.1.0-alpha.1`): the maintainer's. Procyon's own
host keeps its implementation; sharing code between the two is not attempted.

## Agent Notes
- 2026-12-21 claude: design written; slice 1 (`sendril run`) follows in the same session.
