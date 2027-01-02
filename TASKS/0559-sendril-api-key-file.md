# 0559 sendril: read an API key from a file

Status: done
Priority: medium
Subsystem: cli
Depends on: none

## Context
Keys for several servers (DGX Sparks) live in files. `api_key_env` forced exporting each into the
shell, where every program started from it can read them.

## Acceptance Criteria
- `api_key_file` in `[[endpoints]]`, profiles and top-level keys; absolute or `~/`.
- `config refresh` writes the path, never the key, into the profiles it adds.
- Unless secrets are allowed, sandboxed commands cannot read the file and the key is taken out of
  command output, for the leader and its sub-agents.

## Implementation Notes
- `packaging/sendril/src/{config,refresh,team,session,subagents,commands}.rs`.
- Order: `--api-key-env`/`SENDRIL_API_KEY_ENV`, then the profile (variable before file), then the
  top-level keys.

## Agent Notes
- 2026-12-24 claude: done; version 0.4.1 (unpublished). No flag. File tools stay confined to the
  workspace, so a key file inside a workspace can be read by `read_file`: the README says to keep
  it outside.
- 2026-12-24 claude: also `endpoint = "name"` in a profile (same release): `ConfigFile::parse`
  fills URL, protocol and key from the entry; `base_url` beside it is refused, so a key is not sent
  elsewhere. `config refresh` writes references for named endpoints.
- 2026-12-24 claude: a refresh also writes an entry for each local server it finds; a stopped
  keyless `127.0.0.1` entry is not reported. Existing profiles are left as they are.
- 2026-12-24 claude: refresh removes profiles of models their server no longer lists (kept when
  default, named by a team, or with own settings); team profile names may hold `*`.
- 2026-12-24 claude: `config refresh` asks for the default profile in a terminal.
- 2026-12-24 claude: the numbered default question became arrow-key lists (`pick.rs`, `console`
  crate): tick models (`skip_models` remembers the rest), then pick the default.
- 2026-12-24 claude: `machine` on an endpoint, for `calls_per_machine` when tunnels share a host.
- 2026-12-24 claude: `calls_per_machine` on an endpoint too (smallest wins per machine).
- 2026-12-24 claude: fix: a local server got no `[[endpoints]]` entry when all its models already
  had a profile or were skipped; older written profiles now move to `endpoint`.
- 2026-12-24 claude: `@part` + Tab in `chat` completes a workspace file path.
- 2026-12-24 claude: sub-agents work in the person's folder; worktrees only with `worktrees` (each
  Rust build in one took ~13 GB). Writers are no longer capped at 100 steps or by the lead's number.
- 2026-12-24 claude: chat takes notes typed during a turn (`steer.rs`, Unix only), shows members'
  steps live and reports model calls that last.
- 2026-12-24 claude: the lead's reasoning is shown live (`thinking.rs`, `generate_chat_pieces` in
  `sendril-llm` 0.1.3, which needs publishing before the next sendril release).
- 2026-12-25 waiting line: names the member (task-local in `steer.rs`), says how much of the reply has
  arrived (new `StreamPiece::ToolInput` in `fm-llm`, so a call being written counts; Gemini and Ollama
  send calls whole), and gives the type/Ctrl-C hint only once. Not tried against a live model.
- 2026-12-25 pinned note line: `packaging/sendril/src/notebar.rs` keeps the bottom row out of the
  terminal's scroll region and reads keys itself during a turn (unix, terminals only). Found and fixed:
  an approval question could be starved of the input lock by the note reader, so the answer became a
  note (`GAP` in `steer.rs`). Checked in a pseudo-terminal with a fake model; resize and a real
  terminal app not tried.
- 2026-12-26 reviewer and tester now work at the same time (`turns.rs`: a reviewer waits for writers
  only). Per-member time and tokens (`timing.rs`, recorded from each model call in `steer.rs`), live
  `~tok/s` at the right of the note line, a summary after each turn; `timing = false` turns both off.
  Tools time is what a job or turn took outside the model, so it includes approval questions. Checked
  in a pseudo-terminal with a fake model; a real team run not tried.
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
