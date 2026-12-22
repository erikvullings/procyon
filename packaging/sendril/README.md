# sendril

A command-line coding agent for local and hosted models. It is the reference host of the
[`sendril-agent`](https://crates.io/crates/sendril-agent) harness (typed tools, a turn loop that works
with native tool calls and with prompt-described tools, permissions, skills) and talks to models through
[`sendril-llm`](https://crates.io/crates/sendril-llm). It depends on those crates and on nothing else
of [Procyon](https://github.com/erikvullings/procyon).

> **Status: `0.2.0`.** One command (`sendril run`) works; see *Not yet* below.

## Use

```bash
# Read-only: the agent can list, read and search files, and answers.
sendril run "Which file defines the retry policy?" \
  --base-url http://127.0.0.1:11434/v1 --model qwen3:14b

# Let it change files (each change is shown as a diff and asked about) and run commands.
sendril run "Fix the failing test in slug.js" --workspace ./project \
  --base-url http://127.0.0.1:8001/v1 --model Muse-Glimmer-30B-oQ4e --native-tools \
  --allow-edits --allow-exec

# Unattended: answer every question with yes (still refuses sudo, rm -rf ~, ...).
sendril run "Rename the .jpeg files to .jpg" --allow-edits --allow-exec --auto-approve --json
```

The answer streams to stdout; steps, questions and token counts go to stderr. With `--json` stdout
holds exactly one object (`ok`, `answer`, `steps`, `changes`, `usage`, `wall_ms`, `error`).

| Flag | |
|---|---|
| `--base-url URL`, `--model NAME` | any OpenAI-compatible chat endpoint (Ollama, llama.cpp, LM Studio, oMLX, vLLM, hosted APIs); `/v1` is optional |
| `--api-key-env VAR` | the variable that holds the key; the key is never printed or saved |
| `--native-tools` / `--text-tools` | native tool calls, or tools described in the prompt (the default, which weaker models handle better) |
| `--profile NAME` | a `[profiles.NAME]` table of the config file |
| `--workspace DIR` | the folder the agent works in (default `.`) |
| `--allow-edits` | offer `write_file`, `edit_file`, `multi_edit`, `apply_patch` |
| `--allow-exec` | offer `exec` and background processes, run in the OS sandbox |
| `--unsandboxed` | with `--allow-exec`: run commands with your own rights, outside the sandbox (needed where there is none) |
| `--web` | offer `web_fetch` (public pages only) |
| `--search-url URL` | with `--web`: a SearXNG instance for `web_search` (or `SENDRIL_SEARCH_URL`, `search_url` in the config) |
| `--sub-agents` | offer `task`: research by a sub-agent with its own context and read-only file tools |
| `--mcp FILE` | offer the tools of the MCP servers the file lists |
| `--plan` | with `--allow-edits` or `--allow-exec`: read only until you approve the agent's plan |
| `--auto-approve` | answer every approval with yes |
| `--context-window TOKENS` | the model's context window; older history is summarised to stay inside it (default: what the endpoint reports, else 32768) |
| `--max-steps N` | stop after N model calls that made tool calls (**default: no limit**) |
| `--timeout S` | stop the whole run after S seconds |
| `--json` | print one JSON report instead of the answer |
| `--trajectory FILE`, `--atif FILE` | record the run as JSON lines, or as a Harbor ATIF v1.8 document |

Exit codes: `0` answered, `1` ended without an answer (limit, loop, stopped, nothing said), `2` bad
usage or settings, `3` the model endpoint failed.

A model that writes everything into its reasoning (oMLX's Muse-Glimmer does) is read as answering with
that text, so a run does not fail on it.

The agent keeps a todo list for tasks of several steps, printed as it changes. When a person is at
the terminal (and without `--auto-approve`) it may also ask you a question and wait for the answer;
an unanswered question ends the run with exit code 1.

## MCP servers

```json
{
  "mcpServers": {
    "everything": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-everything"] },
    "remote": { "url": "https://example.com/mcp", "headers": { "Authorization": "Bearer ${TOKEN}" } }
  }
}
```

```bash
sendril run "..." --mcp mcp.json
```

`${NAME}` in `env` and `headers` values is read from the environment, so the file need not hold a
secret. Tools appear as `<server>__<tool>`, and each call is asked about. `"trusted": true` lets a
server's tools that declare themselves read-only run unasked. **A server is a program that runs with
your rights, outside the command sandbox, and inherits your environment**: only the file you name is
read, never one found in the workspace.

## Long runs: history compaction

A run has no step limit by default, so its conversation would grow until the endpoint refuses it.
`sendril` keeps it inside the model's context window:

- **The window** is `--context-window` (or `SENDRIL_CONTEXT_WINDOW`, or `context_window` in the config
  file); without one, the endpoint's own report is used (`max_model_len` / `context_length` of the
  `/models` entry: oMLX, vLLM and LM Studio give it, Ollama's `/v1` does not, so set it there);
  without that, a conservative 32768 tokens. The first stderr line of a run says which applies.
- **When:** before a model call, once the last call used more than 80% of the window (or, when the
  endpoint reports no token counts, the conversation takes more than 80% of the window in bytes).
  At most once every four calls.
- **What:** the model itself, through the same endpoint, summarises the older steps (commands run,
  files changed, dead ends, facts still needed). The task, and the newest two steps with their
  results, stay word for word; large old results are cut to one line first, and only if that is not
  enough are the older steps summarised. A compaction that would not make the history smaller is
  skipped.
- **Visible:** a stderr line `compacted history: 14 -> 6 messages`, a `compaction` event in the
  `--trajectory` and `--atif` files, and `"compactions": N` in the `--json` report.
- **If the summary fails** (endpoint error), that is said once and the oldest steps are dropped
  instead, as far as needed; the task and the newest step always stay.
- A window smaller than the instructions and tool descriptions themselves (about 4,000 tokens with
  all tools) cannot be satisfied; compaction then does what it can.

Manual check against a running oMLX or Ollama (the script starts nothing):
`scripts/smoke-sendril-compaction.sh` (a benchmark task with `--context-window 4096`).

## Config

`~/.config/sendril/config.toml` (`$XDG_CONFIG_HOME/sendril/config.toml`, `SENDRIL_CONFIG` overrides,
the platform's config folder on Windows). All keys are optional:

```toml
base_url = "http://127.0.0.1:11434/v1"
model = "qwen3:14b"
api_key_env = "OPENAI_API_KEY"   # the name of the variable, never the key
native_tools = false
timeout = 900                    # seconds for the whole run
context_window = 32768           # tokens; default: the endpoint's report, else 32768
default_profile = "omlx"

[profiles.omlx]
base_url = "http://127.0.0.1:8001/v1"
model = "Muse-Glimmer-30B-oQ4e"
native_tools = true
```

Flags win over the environment (`SENDRIL_BASE_URL`, `SENDRIL_MODEL`, `SENDRIL_API_KEY_ENV`,
`SENDRIL_NATIVE_TOOLS`, `SENDRIL_CONTEXT_WINDOW`), which wins over the chosen profile, which wins over the top-level keys.

## Safety: read this

- **Read-only by default.** Without `--allow-edits` and `--allow-exec` the agent can only list, read and
  search files in the workspace.
- **Commands run in an operating-system sandbox.** With `--allow-exec` a command runs under Seatbelt
  (macOS, `sandbox-exec`) or bubblewrap (Linux, `bwrap` must be installed): it can write only in the
  workspace and the temp folder, cannot read credential folders (`~/.ssh`, `~/.aws`, `~/.config/gh`, ...)
  and has no network. A command may ask for the network or to leave the sandbox; you are asked (the
  question says so), and under `--auto-approve` such a command is refused. The permission policy, your
  answer to each question and the harness's command classifier (which refuses `sudo`, deleting your home
  folder, piping a download into a shell, ... even under `--auto-approve`) still apply on top. Where there is no
  sandbox (Windows, Linux without `bwrap`) `--allow-exec` refuses to start. `--unsandboxed` runs
  commands with your own rights instead, in the workspace as their working folder, where they can reach
  anything you can: use it only with models and endpoints you trust, ideally in a container or a
  throwaway account.
- **Questions go to you.** On a terminal each change (as a unified diff) and each command is asked on
  stderr and answered on stdin (`y`, `n`, `a` = all further file changes). Without a terminal and without
  `--auto-approve` every question is declined, so a run never waits for nobody.
- **The file tools stay in the workspace.** Absolute paths, `..` and symbolic links that lead out are
  refused; secret-looking names (`.env`, `*.pem`, `id_rsa`, `.git-credentials`, ...) and credential
  folders (`.ssh`, `.aws`, ...) are never listed, read, searched or written. Output is redacted for
  things that look like keys. The sandbox, not these checks, limits what a command you allowed can do.
- A file changed after you were shown its diff is not overwritten.
- **The web is off unless `--web`.** It reads public `http`/`https` pages only, never this machine or
  your network, and refuses URLs that look like they carry a secret or a blob of data out. A model
  that can read files and the web can still leak through short requests: do not give it both in a
  folder with secrets it could read. Page text and MCP results are marked as data, not instructions,
  which lowers the risk of prompt injection and does not remove it.

`AGENTS.md` / `CLAUDE.md` files of the workspace (up to the repository root) and `.claude/skills` /
`.agents/skills` folders (project and home) are given to the model.

## Not yet

A sandbox on Windows, an interactive `chat`, saved sessions and `resume`, other wire protocols (Anthropic, Gemini; `sendril-llm` has them). See
[task 0543](https://github.com/erikvullings/procyon/blob/main/TASKS/0543-sendril-cli.md).

## Build

```bash
cd packaging/sendril
cargo test && cargo clippy --all-targets -- -D warnings
cargo run --release -- run "..." --base-url ... --model ...
```

Inside the Procyon repository the harness crates are path dependencies; `node
scripts/check-standalone-agent.mjs` builds and tests the CLI with the published-crate dependency set.

MIT licensed.
