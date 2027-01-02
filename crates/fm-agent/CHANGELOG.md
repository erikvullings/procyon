# Changelog

All notable changes to this crate. Versions are the crate's own (`0.1.0` is the first; independent of the Procyon release version); the crate is
0.x, so a minor version may change the public API. The minimum supported Rust version is the
workspace `rust-version`; CI builds with the pinned toolchain in `rust-toolchain.toml`.

## 0.1.6

- Security: on macOS and Linux a sandboxed command can no longer change `config`, `config.worktree`
  and `hooks` of the repository in a writable folder (submodules included), open the terminal, or,
  with network, reach the sockets of the person's other programs (macOS: any outside the writable
  folders; Linux: session bus, Docker, tmux, SSH agent, X server and those under `/run`).
- Security: file tools refuse to write in `.git` (`paths::is_git_internal`), for every host.
- `Trajectory::joined` makes one run of two parts of a conversation.
- The source's own name is cleaned in a tool name too: a server called `my server` gives
  `my_server__tool`. A saved permission rule with the old spelling has to be written anew.
- `SubAgents::compact` (default: none) makes room in a sub-agent's conversation, as
  `TurnHost::compact` does for the lead's.
- `apply_patch` honours `\ No newline at end of file`, changes the last line of a file without a final
  newline, and refuses a unified diff that renames or copies instead of ignoring the new name.
- `CommandRunner::finished` (default: none) hands the turn loop the background processes that
  ended; `run_turn` tells the model before its next step, or when it would otherwise answer, and
  reports `TurnEvent::ProcessEnded`. A host no longer depends on the model polling `process_output`.
- `CustomEntry::requires` (a new field) reads an agent file's `requires`; checking it is the host's.
  `ToolRegistry::offered` names the tools the model is told about, and `TrajectoryRecorder::tools`
  records them per turn with what withheld the others.
- `Dialect` presents the tools under the names a model was trained on (`canonical`, `qwen-code`);
  `ToolRegistry::set_dialect`. Calls are resolved to our own names, which policy, footprints and
  statistics keep using; a host applies `Dialect::present` to history it sends to a native endpoint.
- `evaluation`: record a tool session once, then compare prompts, descriptions, skills, lessons and
  dialects on replayed results with deterministic graders (`ab_eval` is the opt-in runner).
- `TurnSignal::UnknownName` and `ArgumentAlias` report the names a model reached for; the friction
  weights (`WEIGHT_*`) are public.
- `CallReport::renamed` (a new field) lists the arguments written under another name; `FileChange`
  is serializable.
- Recordings and cassettes are also checked for secrets string by string, so one that starts a line
  or sits in escaped JSON is refused.

## 0.1.5

- `run_sub_agent` runs a nested turn for a host's own delegating tool; its changes are reported as
  the call's.
- `SubAgents::workplace` gives a sub-agent file, change and command capabilities of its own; by
  default it still only reads.
- `TypedTool::starts_early` / `AgentTool::starts_early`: a read-only tool with effects the policy
  does not see can refuse to start before its reply is complete.

## 0.1.4

- `find_skill` searches skills the prompt does not list (`offer_skill_search` offers it when the
  catalogue is cut); `SkillCatalogue::set_unlisted` lists none. A skill with
  `disable-model-invocation: true` is only the person's to load (`Skill::model_invocable`).
- `ranked_hint` matches whole words and ignores common ones; it named nearly every skill before.
- `custom::agent_prompt` and `custom::canonical_tool`: an agent file's persona and tool names,
  those of Claude Code (`Read`, `Bash`) included.
- `CustomEntry::tools` is an `Option`: a block list is read now, and a key that names nothing
  allows nothing. Both gave every tool before.
- `SkillCatalogue::invoke`: the model reads a slash-only skill's files only after the person ran it.
- `deny` and `ask` rules cover every spelling of a path (and ignore case on macOS and Windows);
  `allow` rules are matched against the path meant, not as written.
- The host's permission policy holds for sub-agents (`task` cleared it).
- A project's command or agent file that links outside the project, or to a secret, is not read.
- `custom::command_prompt` and `custom::skill_prompt`: what a request says when the person invokes
  a command or a skill by name, bounded and redacted.
- `SandboxProfile::secrets_in`: folders whose secret-named files a sandboxed command cannot read or
  change (macOS, Linux). A new field, so a profile written out in full needs it. On Linux a denied
  file (not only a folder) is hidden now; `.pgpass` and `.git-credentials` of the home folder too.
- `pdf::pdf_text` extracts the text of a PDF (feature `pdf`), column by column where a page has
  columns.
- `.env.example` is no longer treated as a file that may hold secrets.
- `read_file` takes a `page`: with the `pdf` feature (module `pdf`, rendered by `hayro`), a host
  can show a PDF page to a model that looks at images.
- `kill_process_tree` (moved from Procyon); the bubblewrap sandbox has its own process namespace,
  so a command that is stopped leaves nothing running.
- A command sandbox for Windows: `Mechanism::AppContainer`, set up by the host itself through
  `run_helper`.
- `image_media_type`, `ImageDescriber` and `described_image`: what `read_file`
  does with an image, for a model that sees and one that does not (moved from Procyon).

## Unreleased

## 0.1.3

- `move_file`, `copy_file` and `delete_file` in the new `FileOpsPack` (`register_file_ops`), with
  `FileChanges::move_path` and `copy_file`; both default to a refusal.

## 0.1.2 - 2026-12-21

- Added `compact::compact_turn` and `TurnCompaction`: the whole of a host's `TurnHost::compact` (decide from the `CompactReason` and the byte budget, keep the person's last message and the newest exchanges, cut large old results to a line, summarise the rest with a `SideModel`), moved from Procyon's host so every host shares it.
- Added `os_sandbox`: the OS sandbox for commands (Seatbelt on macOS, bubblewrap on Linux, an honest `Unavailable` elsewhere): `mechanism`, `Mechanism`, `seatbelt_profile`, `bubblewrap_args` and `wrap`, which turns a `SandboxProfile` and a `Command` into a sandboxed one. Moved from Procyon.

## 0.1.1 - 2026-12-21

- Fixed `store::join_path`: a base of only separators (the filesystem root) joined to a relative path gave a path without the leading `/`, which a local store read relative to the working directory. A CLI started in a repository then loaded that repository's `AGENTS.md`/`CLAUDE.md` as "instructions above the working folder". `join_path("/", "a")` is now `/a`; an empty base is still the store's root.

## 0.1.0 - 2026-12-21

The first release.

- Renamed from `fm-agent` to `sendril-agent` (the project name is sendril; the folder stays `crates/fm-agent`). Rust paths change from `fm_agent::` to `sendril_agent::`. Version starts at `0.1.0`.
- First changelog. See `docs/agent-harness/` in the repository for what the crate does.
- Public API reshaped (task 0475): the root holds the harness core; `lessons`, `command_effects`, `compact`, `trajectory`, `cassette`, `checkpoint`, `instructions`, `custom`, `patch`, `edit`, `store`, `output`, `protocol`, `paths`, `schema_check` and `text` are public modules. `TurnOptions::filter_result` takes a `ResultFilter` closure.
- Added `apply_patch`, `ask_person`, `web_search`, image tool results, `run_code` (feature `run-code`), permission policy, retries-aware `ReplySink`, native tool calls kept as values (0463).
