# 0543 The `sendril` command-line coding agent

Status: partial (0.3.0 ready: chat, sessions, protocols, images, Windows sandbox; TUI open)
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
| `--context-window TOKENS` | the model's window; history is summarised to stay inside it (default: the endpoint's report, else 32768) |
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
context_window = 32768   # tokens
default_profile = "omlx"

[profiles.omlx]
base_url = "http://127.0.0.1:8001/v1"
model = "Muse-Glimmer-30B-oQ4e"
native_tools = true
```
Precedence: flag > environment (`SENDRIL_BASE_URL`, `SENDRIL_MODEL`, `SENDRIL_API_KEY_ENV`,
`SENDRIL_NATIVE_TOOLS`, `SENDRIL_CONTEXT_WINDOW`) > chosen profile > top-level keys. The file never holds a key, only the name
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
- **OS sandbox** (2026-12-21, shares `sendril_agent::os_sandbox` with Procyon, task 0476): `--allow-exec`
  runs `sh -c` in Seatbelt (macOS) or bubblewrap (Linux): writes only in the workspace and the temp
  folder, credential folders of `$HOME` unreadable, no network. A call's `network` / `unsandboxed`
  is asked about (the card shows the warning) and refused under `--auto-approve`. With no mechanism
  (Windows, Linux without `bwrap`) `--allow-exec` ends with exit 2 and a message unless `--unsandboxed`
  is given, which runs `sh -c` / `cmd /C` with the person's own rights. `--help`, the README and the
  first stderr line of a run say which of the two applies. `exec` timeouts and output bounds apply.
- Interrupt type is `Infallible`: no interactive interrupts (ask_person, plan) in slice 1.

## Module layout (`packaging/sendril/src`)
| Module | Holds |
|---|---|
| `main.rs` | clap entry, exit codes |
| `cli.rs` | `Cli`, `Command`, `RunArgs` (clap derive) and their conversion to `RunSettings` |
| `config.rs` | `ConfigFile` (serde/toml), `Settings` resolution (flags/env/profile), `ConfigError` |
| `endpoint.rs` | URL normalisation, `LlmProbeRequest` construction, key from env |
| `model.rs` | `EndpointHost: TurnHost` over `ReqwestLlmProbeTransport`, reasoning-only fallback, retry notices, `compact` (summary through the same endpoint, `fit_messages` backstop) |
| `window.rs` | `ContextWindow`: setting → endpoint report (`discover_model_limits`) → 32768; byte budgets |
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
- Sub-agents (`task`), plan mode / `exit_plan_mode`, `ask_person`, `todo` UI.
- TUI, interactive `chat`, resume.
- `web_fetch`/`web_search` (`--allow-web`), `summarize_file` (a side model exists now; still hidden), image reads, notes.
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
- 2026-12-21 claude: design written; slice 1 (`sendril run`) built in the same session.
- 2026-12-21 claude, slice 1 done (`packaging/sendril`, `0.1.0-alpha.1`, **not published**):
  - Built as designed; the only deviation is that `sendril-mcp` is not a dependency yet (nothing uses
    it), so the CLI depends on `sendril-agent` and `sendril-llm`. Interrupt type is `Infallible`.
  - Tests (77, no network, tempdirs): path confinement incl. symlinks (unix-gated), secret names,
    file tools, edit/create/replace/delete with approval/decline/stale-file, terminal prompt parsing,
    exec (timeout, bounded output, dangerous refused under auto-approve, background), config
    precedence, flag parsing, reasoning-only replies, and whole runs over a scripted model
    (read-only cannot edit, auto-approve edits, declined approvals reach the model, text and native
    protocols, step limit, endpoint failure, trajectory/ATIF files, instructions and skills in the
    prompt). `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` clean.
  - CI: `scripts/check-standalone-agent.mjs` copies the CLI into the temporary workspace (its own
    `[workspace]` table dropped) and refuses any path dependency beyond the three harness crates;
    `cargo test` and `cargo doc -D warnings` pass there offline.
  - Benchmark: `sendril` harness in `scripts/agent-bench` (`--sendril "<command>"`), argument
    test in `agent-bench.test.mjs`.
  - Smoke (real endpoints, 1 run each, release build): oMLX Muse-Glimmer-30B-oQ4e `--native-tools`
    tasks 001, 003, 005 pass (55 s, 61 s, 57 s; 6-7 model calls); Ollama qwen3:14b text protocol
    tasks 018, 004 pass (94 s; 004 needed a second `apply_patch` after one of three files failed).
    Five runs prove wiring, not quality: no statistics.
  - Not done: MCP (`--mcp`), sub-agents, plan mode, `ask_person`, web tools, `summarize_file` (hidden: no side
    model), history compaction (the host has none, so a long run grows its conversation until the
    endpoint refuses it), other wire protocols, saved sessions/resume, interactive `chat`, Windows
    run of the tests (written to avoid Unix paths; only macOS run locally, Linux in CI).
- 2026-12-21 claude: command sandbox: `sendril_agent::os_sandbox` (moved from fm-application); `sendril run --allow-exec` is sandboxed by default, refuses without a mechanism unless `--unsandboxed`. Verified on macOS only (unit tests for profile/args, real runs: write outside denied, write inside ok, `.ssh` of a fake HOME unreadable, network blocked, `network`/`unsandboxed` refused under auto-approve, no-mechanism refusal). Linux runs in the CI `standalone-agent` job with bubblewrap installed (tests skip when user namespaces are restricted); Windows has no sandbox. The benchmark harness runs sandboxed.
- 2026-12-21 claude: history compaction. `--context-window` / `context_window` / `SENDRIL_CONTEXT_WINDOW`, else `discover_model_limits` of `sendril-llm` (oMLX `max_model_len`, 5 s timeout), else 32768; the source is the second stderr line. `EndpointHost::compact` calls the new shared `sendril_agent::compact::compact_turn` (moved out of Procyon's `AgentTurnHost`, which now uses it too; additive, CHANGELOG Unreleased) with a side model that is the same endpoint (fresh context, no tools). Budget = 3 bytes/token of the window minus system prompt, tool specs and 1,024 tokens of answer room (never under a quarter); `TurnOptions::context_window` makes the loop ask once a call used >80% of the window (without usage counts: by bytes). Newest two exchanges and the task stay verbatim; summary that is not smaller is dropped and not retried for four messages; a failing summary is reported once, then `fit_messages` bounds the request (the task and newest step stay). Visible: stderr `compacted history: N -> M messages`, `compaction` trajectory/ATIF event, `compactions` in `--json`. Tests (+25): flag/env/profile precedence and bad values, default/endpoint/setting window, budgets, host compaction (kept/dropped, due by provider count, failure, futile summary), whole scripted runs in a 4096 window that complete with the task intact, roomy window never compacts. Smoke (oMLX Muse-Glimmer-30B-oQ4e, `--native-tools`, task 004, `--context-window 4096`, `scripts/smoke-sendril-compaction.sh`): passes, one compaction, check passes. Not done: recovery from a context-too-long error of the endpoint (`sendril-llm` has no error kind for it; such a refusal ends the run as an endpoint failure), the side model's token cost is not in the usage line, Ollama's `/v1` reports no window (set it), only macOS run by hand.
- 2026-12-22 claude: 0.2.0 (not published): `todo` (with a person present, in plan mode or for a team lead), `ask_person` (only with a person at the
  terminal), `--plan`, `--web`/`--search-url` (`web.rs`: public addresses only, no named local
  hosts, no PDF, no summarising of long pages), `--sub-agents` (`subagents.rs`; their tokens are added
  to the report, not the trajectory), `--mcp` (`mcp.rs`, `sendril-mcp`; no tool search, so every
  schema is sent). Interrupt type is now `sendril_agent::Question`. One smoke run against oMLX
  Muse-Glimmer used todo, an MCP tool, `web_fetch` and `task` successfully; `--plan`, `ask_person`
  and `web_search` are covered by tests only. The benchmark was not rerun with the added `todo` tool.

## Config file and file operations (2026-12-22)

- `move_file`, `copy_file`, `delete_file` (`sendril-agent` 0.1.3, `FileOpsPack`), offered with `--allow-edits`.
- `config.toml` holds every `run` setting; `--no-*` flags override; `sendril config refresh|path`;
  first run without a file refreshes. Refresh only adds (`toml_edit`).
- Server discovery moved from Procyon to `sendril-llm` 0.1.1 (`LOCAL_SERVERS`, `find_local_servers`);
  Procyon still offers Ollama, LM Studio and oMLX.
- Not done: a server that wants a key and is not in `[[endpoints]]` looks like no server.

## 0.3.0 (2026-12-22)

- `sendril chat` with saved sessions (`--continue`, `--resume`, `sessions`); `--protocol`
  (Anthropic, Gemini, Responses, Ollama); shortening after a refusal for length
  (`LlmError::ContextTooLong`, `sendril-llm` 0.1.2); `--vision`; Windows AppContainer sandbox
  (`sendril-agent` 0.1.4). Endpoint routes and image description moved from Procyon into the crates.
- Procyon's chat store was not moved: it is tied to the application's DTOs.
- Not run on Windows yet: the sandbox is cross-checked from macOS; CI job `windows-sandbox` is its
  first real run.
- 2026-12-23 claude: Windows sandbox and CLI tests passed in CI (`windows-sandbox`, `94227e69`).
- 2026-12-31 claude: status kept partial. 0.3.0 has run, chat, sessions, protocols, images, Windows sandbox. Open: TUI.
- 2027-01-02 claude: security fixes from the 0543/0559 review: approval questions name sandbox escape,
  network and background and cannot be drawn over or answered by typing ahead; a key goes only to its
  own server and every key of the config is kept from commands; paths are checked again after the
  answer; `.git` configuration and hooks, the terminal and other programs' sockets are out of reach of
  sandboxed commands; MCP redirects stay on one origin. Linux rules not run locally (CI job
  `standalone-agent`); Windows has no git or socket rules. Open from the review: timeouts and
  stopping, config refresh, lost context, lost edits, smaller items.
- 2027-01-02 claude: batch 2 of that review. Stopping: the time limit covers start-up, Ctrl-C or a signal
  ends an open question, a daemon that holds the output open no longer hangs `exec`, a closed stdout
  ends the run, output files are checked first. Refresh: only certainly gone models are removed (with a
  backup), comments, links and permissions stay. Context: typed notes no longer replace the task, older
  turns and members' jobs are summarised. Edits: changes to one file wait for each other, files are
  replaced whole and keep line ends, mark and mode. Checked with the real binary and a fake model on
  macOS; no real model. The Linux rules of batch 1 passed in CI. Open: the smaller items.
- 2027-01-02 claude: batch 3 of that review, and its last. `grep` names files too large to search, a file
  ending in half a character is read to its end, a stopped turn stops its search; web pages are read in
  their own character set; MCP server names are cleaned; `--trajectory` keeps what came before `/team`; two
  chats on one session no longer overwrite each other; "any free one" goes where there is room; the
  reviewer hears of files commands wrote; a move never replaces a file that appeared (Linux, macOS).
  `converse` is split into `session/desk.rs` (preparation), `talk.rs` (turns) and `log.rs` (record).
  Batch 2 passed in CI on Linux and Windows. Left as is: one table for the permission switches
  (judgement call), a case-only rename on macOS is refused.
