# sendril

A command-line coding agent for local and hosted models. It is the reference host of the
[`sendril-agent`](https://crates.io/crates/sendril-agent) harness (typed tools, a turn loop that works
with native tool calls and with prompt-described tools, permissions, skills) and talks to models through
[`sendril-llm`](https://crates.io/crates/sendril-llm). It depends on those crates and on nothing else
of [Procyon](https://github.com/erikvullings/procyon).

> **Status: `0.3.0`.** `sendril run`, `sendril chat` and `sendril config` work; see *Not yet* below.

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

## Piped input

```bash
cargo build 2>&1 | sendril run "Why does this fail?"
```

What is piped or redirected into `run` goes with the task, marked as data, at most 64 KiB (the start
and the end of a longer input). Without a task argument it is what the model is asked about. Only a
pipe or a file is read: not a terminal, `/dev/null`, or a socket that a program which started
`sendril` leaves open (on Windows: anything that is not a terminal). With piped input there is
nobody to answer questions, so use the allow flags with `--auto-approve` for work that changes
things.

## Other APIs

```bash
# The key stays in its variable. Anthropic and Gemini are recognised by their address.
sendril run "..." --base-url https://api.anthropic.com --model MODEL --api-key-env ANTHROPIC_API_KEY
```

## Chat

```bash
sendril chat                      # talk, message by message
sendril chat "Where is retry?"    # with a first message
sendril chat --continue           # go on with the latest chat of this folder
sendril sessions                  # list saved chats
sendril chat --resume 1766412-4321   # in use elsewhere too: this chat goes on as a new session
```

`chat` takes the flags of `run`. Arrow keys edit the line and go through the history (kept beside
the sessions); Tab completes commands; a line ending in `\` goes on in the next, and pasted text
stays one message. Type `@` and part of a file name anywhere in the line, then Tab, to put in its
path (`@0484` gives `TASKS/0484-….md`; ignored and secret files are not offered). Ctrl-C stops the running turn and the chat goes on; at the prompt, twice leaves,
as do `/exit` and Ctrl-D.

**While a turn runs** you can type a note and press Enter: the lead, and members at work, get it at
their next step (not on Windows yet). The note has its own line at the bottom of the terminal, and
output scrolls above it; what you have not entered when the turn ends waits at the next prompt. A `/command` typed then, or a note the turn ended before
taking, is used at the next prompt. A member's steps are shown as it takes them, and a model call
that lasts is reported every half minute, with the member's name, how much of its reply has
arrived, or `in the queue` while it waits for its machine. The reasoning
of the lead (or of the single model) is shown dimmed as it arrives, when the endpoint sends it.

**Where the time goes.** While a turn runs, the right end of the note line shows how long it has
run and each open call's speed (`~` marks a guess from what has arrived). After the turn, a summary
tells for the lead and each member the time waiting for a machine, in the model, and on tools and
approvals, with calls, tokens and tokens per second. Members that work side by side add up to more
than the turn took. `timing = false` in the config file turns both off.

| Command | |
|---|---|
| `/help` | list the commands, agents and skills |
| `/clear` | start a new chat (the old one stays saved) |
| `/compact` | summarise the earlier messages now |
| `/model NAME` | ask another model of the same endpoint; `/model` shows the current one |
| `/team NAME` | take another team of the config (background tasks are stopped); `/team` shows the current one |
| `/tasks`, `/tasks stop N` | the sub-agents working in the background; end one |
| `/<command> args` | a prompt of your own: `.claude/commands/<command>.md` or `.agents/commands/`, in the project or your home folder, with `$ARGUMENTS` or `$1`..`$9` |
| `/<skill> args` | give the model that skill's instructions, with what you typed |
| `/<agent> args` | have this turn done as that agent |

The conversation is saved after every turn in `~/.local/state/sendril/sessions`
(`$XDG_STATE_HOME`, `SENDRIL_STATE`; the local data folder on Windows), readable by you only. It
holds what was said and what the tools returned, so treat it like the files it read. A chat is only
resumed in the folder it was about.

The answer streams to stdout; steps, questions and token counts go to stderr. With `--json` stdout
holds exactly one object (`ok`, `answer`, `steps`, `changes`, `usage`, `wall_ms`, `error`).

| Flag | |
|---|---|
| `--base-url URL`, `--model NAME` | the endpoint and model: any OpenAI-compatible chat endpoint (Ollama, llama.cpp, LM Studio, oMLX, vLLM, hosted APIs), or another with `--protocol`; `/v1` is optional |
| `--api-key-env VAR` | the variable that holds the key; the key is never printed or saved |
| `--protocol NAME` | `openai` (default), `responses`, `anthropic`, `gemini` or `ollama`; `api.anthropic.com` and Google's address are recognised |
| `--vision` | the model can look at images: `read_file` hands them over, or with text tools has the model describe them; a PDF page can be seen the same way (its text is read without this) |
| `--native-tools` / `--text-tools` | native tool calls, or tools described in the prompt (the default, which weaker models handle better; `anthropic`, `gemini` and `responses` default to native) |
| `--profile NAME` | a `[profiles.NAME]` table of the config file |
| `--workspace DIR` | the folder the agent works in (default `.`) |
| `--allow-edits` | offer `write_file`, `edit_file`, `multi_edit`, `apply_patch`, `move_file`, `copy_file`, `delete_file` |
| `--allow-exec` | offer `exec` and background processes, run in the OS sandbox; the agent is told when a background process ends |
| `--unsandboxed` | with `--allow-exec`: run commands with your own rights, outside the sandbox (needed where there is none) |
| `--allow-secrets` | let commands read secret files and the API key variable (see *Safety*) |
| `--web` | offer `web_fetch` (public pages only) |
| `--search-url URL` | with `--web`: a SearXNG instance for `web_search` (or `SENDRIL_SEARCH_URL`, `search_url` in the config) |
| `--sub-agents` | offer `task`: a job done by a sub-agent with its own context, which may do what the run may |
| `--team NAME` | work as a team of the config file (see *Teams and sub-agents*) |
| `--mcp FILE` | offer the tools of the MCP servers the file lists |
| `--require TOOL` | ask no model unless this tool can be used (repeat it, or separate names with commas) |
| `--plan` | with `--allow-edits` or `--allow-exec`: read only until you approve the agent's plan |
| `--auto-approve` | answer every approval with yes |
| `--context-window TOKENS` | the model's context window; older history is summarised to stay inside it (default: what the endpoint reports, else 32768) |
| `--max-steps N` | stop after N model calls that made tool calls (**default: no limit**) |
| `--timeout S` | stop the whole run after S seconds, connecting MCP servers and reading piped input included (exit code 1); not for a chat |
| `--json` | print one JSON report instead of the answer |
| `--no-allow-edits`, `--no-web`, ... | turn a switch off that the config file has on |
| `--trajectory FILE`, `--atif FILE` | record the run as JSON lines, or as a Harbor ATIF v1.8 document |

Exit codes: `0` answered, `1` ended without an answer (limit, loop, stopped, nothing said), `2` bad
usage or settings, `3` the model endpoint failed.

A model that writes everything into its reasoning (oMLX's Muse-Glimmer does) is read as answering with
that text, so a run does not fail on it.

When a person is at the terminal (and without `--auto-approve`), the agent keeps a todo list for
work in several stages, printed as it changes, and may ask you a question and wait for the answer;
an unanswered question ends the run with exit code 1.

## Skills and agents

Skills (`.claude/skills/<name>/SKILL.md` or `.agents/skills/`, in the project or your home folder)
are listed to the model by name and description, at most 40; it loads one when it needs it, searches
the rest with `find_skill`, and is told which may match your message. `skill_list = false` in the
config lists none. A skill with `disable-model-invocation: true` is only yours to run, as `/<name>`.

An agent (`.claude/agents/<name>.md` or `.agents/agents/`) is who to act as, for one turn:

```markdown
---
description: Reviews changes
tools: Read, Grep, Glob
---
You review code and never edit it.
```

```bash
sendril run --agent reviewer "check src/"   # in a chat: /reviewer check src/
```

`tools` only narrows what the run already allows (`--allow-edits` and `--allow-exec` still decide),
takes Claude Code's names or ours, and such an agent starts no sub-agents. Without `tools` it has
what the run has; an empty list runs nothing. A scoped form like `Bash(git:*)` is not understood and gives nothing. When a
command, an agent and a skill share a name, the command or agent wins, the project's before yours.

`requires` (same names) lists the tools the agent cannot do without; `--require TOOL` says so for
every turn of a run. When one is missing (its flag was not given, a rule denies it, nobody can
approve it, the agent's own `tools` leave it out) the turn ends at once with the reason and exit
code 1, and no model is asked. A team member or sub-agent is held to its file's `requires` too.
The trajectory has a `tools` event per turn: what was required, what was offered, and what withheld
the rest (`agent`, `flags`, `policy` or `host`).

## Teams and sub-agents

With `--sub-agents` the model can hand a job to a sub-agent (`task`) that starts with a clean
context. A team says which model, on which machine, does which job:

```toml
team = "balanced"            # optional: the team used without --team
calls_per_machine = 1        # model calls at once on one machine (two servers there share its memory)

[teams.balanced]
lead = "spark1-vllm/glm"     # profiles; the lead talks to you, plans and delegates

[teams.balanced.members]
reviewer = "omlx/qwen3-coder"
executor = ["spark2-sglang/qwen3-coder", "ollama/devstral"]   # any free one: where there is most room
```

```bash
sendril chat --team balanced          # then, if you like: /reviewer the last change
sendril team list                     # the teams
sendril team show balanced            # member, profile, model, endpoint
sendril team check balanced           # which endpoints answer and serve their model
```

A machine is the host in the URL. Where that does not tell them apart, as with tunnels that are all
`localhost`, name it on the endpoint: `machine = "spark-0"`. An endpoint may also give
`calls_per_machine` for its machine, in place of the top-level number: a vLLM or SGLang server
takes several calls at once, Ollama on a laptop rarely more than one. Where two endpoints of one
machine differ, the smaller number holds.

A profile name in a team may hold `*`, so the team does not break when a server changes its model:
`lead = "alzeo-1/*"` (it must match one profile), `reviewer = "alzeo-*/mistral-5-nano"` (whichever
servers serve it), `executor = ["alzeo-0/*", "alzeo-2/*"]` (any free one of all they match).

A member is an agent file (below) or a built-in role; a file of a role's name replaces its prompt and
tools, not what it may do. Without a role's name, a file's member may do what the run may.

| Role | May | |
|---|---|---|
| `architect` | read | designs, or gives a second opinion |
| `executor` | change files, run commands | |
| `reviewer` | read | is shown the diffs sub-agents made, and told which other files were written meanwhile (by commands or by you); waits for those still writing |
| `tester` | run commands | waits for the executors, not for a reviewer; in a worktree, what it changes is thrown away |

- **Nobody gets more than the run.** Without `--allow-edits` and `--allow-exec` every sub-agent only
  reads. Each change and command is asked about as yours are, naming who asks.
- **Your folder.** Sub-agents work in the folder you do, so builds share one cache; the lead gives
  those running side by side their own files. With `--worktrees` (`worktrees = true`) one that
  changes things gets a temporary `git worktree` instead, holding your files as they are,
  uncommitted changes included, and building from scratch there. Secret files and ignored files
  are not copied or brought back, links are not followed, hooks of the repository do not run and git
  fetches nothing. Worktrees live beside the saved sessions, and commands in one cannot read your
  folder's secret files either. When it finishes, its changes are merged into your folder; what
  overlaps with other changes is **not** written but reported to the lead, and the worktree is kept.
  Outside git (or before the first commit) there are none.
- **Steps.** A member is held to `max_steps` of the run only (none by default); the lead cannot
  give a job a smaller one.
- **Background.** In a chat the lead may start a task in the background: you go on talking, its
  report joins the conversation with your next message, and it asks for approvals when you press
  Enter. Leaving the chat stops it.
- A member whose endpoint does not answer is tried on its next profile and is otherwise reported;
  its job never moves to the lead's model on its own.
- The report (`--json`, `members`) and trajectory say what each member used; a saved chat records the
  team (no keys). Teams and profiles come from your config only, never from the workspace.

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

- **A refusal for length** (the window was smaller than thought) halves the room, shortens the
  history and asks again, up to three times.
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
- **Earlier turns of a chat** are summarised the same way before they would be dropped. What you type
  during a turn is added to it and does not replace the task. Team members' jobs are summarised too.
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
the platform's config folder on Windows).

```bash
sendril config refresh   # create it, or add what it lacks
sendril config path      # where it is
```

A first `sendril run` without a config file and without `--base-url` (or `SENDRIL_BASE_URL`) does a
refresh by itself. A refresh asks the model servers on this machine for their models (model lists
only, loopback only): Ollama (11434), LM Studio (1234), oMLX (8000, 8001), llama-server or
`mlx_lm.server` (8080), mlx-serve (11234), Jan (1337), Unsloth Studio (8888), vLLM (8000) and SGLang
(30000). It writes every switch with its default and one profile per chat model, named
`server/model`. It never changes what is in the file, but it **removes the profile of a model its
server no longer lists** (the old file is kept in `config.toml.bak`). Such a profile stays, and is
reported, when it is the `default_profile`, a team names it, or you gave it settings or a comment; a
server that does not answer, or whose list may be cut short, changes nothing. A file made by an older
version may say `native_tools = false`: remove that line to let the protocol decide. In a terminal,
`config refresh` then shows every model: move with the arrow keys, tick with space, and Enter saves
(Esc keeps things as they are). An unticked model loses its profile and is listed in `skip_models`,
so later refreshes leave it out; the file as it was is kept in `config.toml.bak`. Then pick the
default the same way; it starts on the current one. An `[[endpoints]]` entry may give `name` (its profiles are `name/model`) and
`protocol`. A new file starts on the first model that is not an Ollama `cloud` one; change
`default_profile` to taste.

```toml
default_profile = "omlx/Muse-Glimmer-30B-oQ4e"
native_tools = false
allow_edits = false
allow_exec = false
unsandboxed = false
allow_secrets = false
web = false
sub_agents = false
auto_approve = false
plan = false
vision = false
# base_url, model, api_key_env (the name of the variable, never the key), timeout, max_steps,
# protocol, context_window, search_url and mcp (relative to this folder) have no default.

[profiles."omlx/Muse-Glimmer-30B-oQ4e"]
base_url = "http://127.0.0.1:8001/v1"
model = "Muse-Glimmer-30B-oQ4e"
native_tools = true              # any setting may be set per profile

# A server elsewhere, or one that needs a key (Unsloth Desktop does):
[[endpoints]]
name = "unsloth"
protocol = "openai"
base_url = "http://127.0.0.1:8888/v1"
api_key_env = "UNSLOTH_API_KEY"
```

Instead of `api_key_env`, an endpoint, a profile or the top-level keys may give `api_key_file`: a
file that holds the key on one line, absolute or starting with `~/`. The config then holds only the
path, and no variable is needed. Keep the file outside your workspaces. Unless secrets are allowed,
sandboxed commands cannot read it and the key is taken out of what commands print. A refresh copies
the setting into the profiles it adds; it does not change profiles that exist.

A profile may name an endpoint in place of its own `base_url`: `endpoint = "spark-1"`. The URL,
protocol and key then come from the `[[endpoints]]` entry of that name, so they are written once; a
protocol or key the profile gives itself wins. A refresh writes new profiles this way: for a server
it found itself it adds the `[[endpoints]]` entry too, and older profiles of that server that hold
nothing of your own are changed to name it.

```toml
[[endpoints]]
name = "spark-1"
base_url = "http://spark-1:8000/v1"
api_key_file = "~/.config/spark/spark-1-api-key"

[profiles."spark-1/qwen3-coder"]
endpoint = "spark-1"
model = "qwen3-coder"
```

**A key goes only to its own server.** With `--base-url` or `SENDRIL_BASE_URL`, or in a profile with
a URL or `endpoint` of its own, the key of another server in the file is not sent: give the profile
its key, or name a variable with `--api-key-env`. An `[[endpoints]]` entry with that URL supplies its
key, and a top-level key without a top-level URL holds for every profile with a plain `base_url`.

Flags win over the environment (`SENDRIL_BASE_URL`, `SENDRIL_MODEL`, `SENDRIL_API_KEY_ENV`,
`SENDRIL_PROTOCOL`, `SENDRIL_NATIVE_TOOLS`,
`SENDRIL_CONTEXT_WINDOW`, `SENDRIL_SEARCH_URL`), which wins over the chosen
profile, which wins over the top-level keys. A run says on stderr what the file allowed. Only your own
config file is read, never one in the workspace.

## Permission rules

Rules in the config file decide single calls, at the top or in a profile (both apply):

```toml
[[permissions]]
tool = "exec"              # a tool name; * matches any text
pattern = "git status*"    # a path, command line or URL; without one, every call of the tool
permission = "allow"       # allow, ask or deny

[[permissions]]
tool = "*"
pattern = "secrets/*"
permission = "deny"
```

`deny` wins over `ask`, `ask` over `allow`, and `deny` holds under `--auto-approve` and for
sub-agents. A rule offers no tool: `--allow-edits` and `--allow-exec` still decide that, and `allow`
rules are ignored in a run that only reads or plans. An `allow` pattern covers one plain command
only, and a dangerous line, or one that leaves the sandbox, is still asked about. Rules match what a
call names (a path however it is spelled, and ignoring case on macOS and Windows), not what it then
touches: a `grep` over a folder above a denied one still reads it. They are a convenience, not a
wall. The sandbox and the secret names are the walls.

## Safety: read this

- **Read-only by default.** Without `--allow-edits` and `--allow-exec` (or the same in your config file)
  the agent can only list, read and search files in the workspace. `auto_approve = true` in the file
  removes the questions from every run: put it in one profile rather than at the top.
- **Commands run in an operating-system sandbox.** With `--allow-exec` a command runs under Seatbelt
  (macOS, `sandbox-exec`), bubblewrap (Linux, `bwrap` must be installed) or in an AppContainer
  (Windows, see below): it can write only in the
  workspace and the temp folder, cannot read credential folders (`~/.ssh`, `~/.aws`, `~/.config/gh`, ...)
  and has no network. It cannot change the `.git/config` and hooks of a workspace that is a
  repository, which would run programs outside the sandbox at your next `git` command (macOS and
  Linux; a repository in a subfolder is not covered), nor reach your terminal. With the network it
  still cannot give orders to your other programs over their sockets, such as Docker or tmux (on
  Linux: the known ones). A command may ask for the network or to leave the sandbox; you are asked (the
  question says so), and under `--auto-approve` such a command is refused. What a finished command
  left running is ended, except on Windows; a server belongs in a background command. The permission policy, your
  answer to each question and the harness's command classifier (which refuses `sudo`, deleting your home
  folder, piping a download into a shell, ... even under `--auto-approve`) still apply on top. Where there is no
  sandbox (Linux without `bwrap`) `--allow-exec` refuses to start. `--unsandboxed` runs
  commands with your own rights instead, in the workspace as their working folder, where they can reach
  anything you can: use it only with models and endpoints you trust, ideally in a container or a
  throwaway account.
- **Secret files** (`.env`, keys, `.git-credentials`, ... by name; `.env.example` is not one) cannot
  be read or changed by a command in the macOS and Linux sandbox: those of the workspace (and, on
  macOS, of the temp folder), and those at the top of the home folder and the folders above the
  workspace. On Linux only files that exist when the command starts are hidden, at most 500 of them,
  and not below `.git`, `node_modules` or `target`. Commands are not given the `--api-key-env`
  variable or any other key variable the config names, and the values are taken out of what they
  print; on macOS a command that goes looking can
  still read it from the memory of `sendril`, so treat a command you allow as able to know the key. Under `--unsandboxed` and on Windows only a line that names an existing
  secret file is refused, which stops accidents and no more. A secret that was ever committed can
  still be read from git. `--allow-secrets` (or `allow_secrets = true`) turns this off, for
  projects whose build or tests need those files.
- **On Windows** the command runs in an AppContainer: besides the workspace and a temp folder of its
  own it reads only the system folders (`Windows`, `Program Files`), so **tools installed in your
  profile (rustup, per-user Node or Python) cannot run** without `--unsandboxed`. An access entry
  that names only this sandbox is added to the workspace folder and stays there. A workspace that
  holds credential folders (your profile folder itself) is refused.
- **Questions go to you.** On a terminal each change (as a unified diff) and each command is asked on
  stderr and answered on stdin (`y`, `n`, `a` = all further file changes). Without a terminal and without
  `--auto-approve` every question is declined, so a run never waits for nobody.
  Control characters in what a model writes are shown as codes, so it cannot draw over a question, and
  what you typed before a question appeared does not answer it.
- **The file tools stay in the workspace.** They never write in `.git`, and check again after your
  answer that a path still leads where it did. Absolute paths, `..` and symbolic links that lead out are
  refused; secret-looking names (`.env`, `*.pem`, `id_rsa`, `.git-credentials`, ...) and credential
  folders (`.ssh`, `.aws`, ...) are never listed, read, searched or written. Output is redacted for
  things that look like keys. The sandbox, not these checks, limits what a command you allowed can do.
- A file changed after you were shown its diff is not overwritten. Moves and copies never overwrite;
  `delete_file` removes one file or one empty folder, and links are left alone.
- **The web is off unless `--web`.** It reads public `http`/`https` pages only, never this machine or
  your network, and refuses URLs that look like they carry a secret or a blob of data out. A model
  that can read files and the web can still leak through short requests: do not give it both in a
  folder with secrets it could read. Page text and MCP results are marked as data, not instructions,
  which lowers the risk of prompt injection and does not remove it.

`AGENTS.md` / `CLAUDE.md` files of the workspace (up to the repository root) and `.claude/skills` /
`.agents/skills` folders (project and home) are given to the model.

## Not yet

A full-screen interface and images pasted into a chat. See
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
