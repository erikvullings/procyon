# sendril

A command-line coding agent for local and hosted models. It is the reference host of the
[`sendril-agent`](https://crates.io/crates/sendril-agent) harness (typed tools, a turn loop that works
with native tool calls and with prompt-described tools, permissions, skills) and talks to models through
[`sendril-llm`](https://crates.io/crates/sendril-llm). It depends on those crates and on nothing else
of [Procyon](https://github.com/erikvullings/procyon).

> **Status: `0.1.0-alpha.1`, not published.** One command (`sendril run`) works; see *Not yet* below.
> The crates.io release `0.0.1` is a placeholder.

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
| `--allow-exec` | offer `exec` and background processes |
| `--auto-approve` | answer every approval with yes |
| `--max-steps N` | stop after N model calls that made tool calls (**default: no limit**) |
| `--timeout S` | stop the whole run after S seconds |
| `--json` | print one JSON report instead of the answer |
| `--trajectory FILE`, `--atif FILE` | record the run as JSON lines, or as a Harbor ATIF v1.8 document |

Exit codes: `0` answered, `1` ended without an answer (limit, loop, stopped, nothing said), `2` bad
usage or settings, `3` the model endpoint failed.

A model that writes everything into its reasoning (oMLX's Muse-Glimmer does) is read as answering with
that text, so a run does not fail on it.

## Config

`~/.config/sendril/config.toml` (`$XDG_CONFIG_HOME/sendril/config.toml`, `SENDRIL_CONFIG` overrides,
the platform's config folder on Windows). All keys are optional:

```toml
base_url = "http://127.0.0.1:11434/v1"
model = "qwen3:14b"
api_key_env = "OPENAI_API_KEY"   # the name of the variable, never the key
native_tools = false
timeout = 900                    # seconds for the whole run
default_profile = "omlx"

[profiles.omlx]
base_url = "http://127.0.0.1:8001/v1"
model = "Muse-Glimmer-30B-oQ4e"
native_tools = true
```

Flags win over the environment (`SENDRIL_BASE_URL`, `SENDRIL_MODEL`, `SENDRIL_API_KEY_ENV`,
`SENDRIL_NATIVE_TOOLS`), which wins over the chosen profile, which wins over the top-level keys.

## Safety: read this

- **Read-only by default.** Without `--allow-edits` and `--allow-exec` the agent can only list, read and
  search files in the workspace.
- **There is no operating-system sandbox yet.** With `--allow-exec` a command runs on your computer with
  your rights, in the workspace as its working folder, and can reach anything you can. What stands
  between the model and your machine is the permission policy, your answer to each question, and the
  harness's command classifier, which refuses plainly dangerous lines (`sudo`, deleting your home folder,
  piping a download into a shell, ...) even under `--auto-approve`. Use `--allow-exec` with models and
  endpoints you trust, ideally in a container or a throwaway account.
- **Questions go to you.** On a terminal each change (as a unified diff) and each command is asked on
  stderr and answered on stdin (`y`, `n`, `a` = all further file changes). Without a terminal and without
  `--auto-approve` every question is declined, so a run never waits for nobody.
- **The file tools stay in the workspace.** Absolute paths, `..` and symbolic links that lead out are
  refused; secret-looking names (`.env`, `*.pem`, `id_rsa`, `.git-credentials`, ...) and credential
  folders (`.ssh`, `.aws`, ...) are never listed, read, searched or written. Output is redacted for
  things that look like keys. None of this restricts what a command you allowed can do.
- A file changed after you were shown its diff is not overwritten.

`AGENTS.md` / `CLAUDE.md` files of the workspace (up to the repository root) and `.claude/skills` /
`.agents/skills` folders (project and home) are given to the model.

## Not yet

MCP servers, an OS sandbox for commands, sub-agents, plan mode, an interactive `chat`, saved sessions
and `resume`, web access, other wire protocols (Anthropic, Gemini; `sendril-llm` has them). See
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
