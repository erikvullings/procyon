# 0423 Tool dialects: present tools in the names a model was trained on

Status: done
Priority: low
Subsystem: backend, agent, settings
Depends on: 0408, 0411

## Context
Part of the self-improving harness (0408–0411): adapt the harness to the model, instead of
fine-tuning the model to the harness. Open-weight coding models are trained with RL in particular
harnesses (for example Qwen3-Coder with Qwen Code, a Gemini CLI fork). They expect that
harness's tool names, argument names and argument meanings. Small local models (7–30B) generalise
worst, so they gain most.

What matters, in order:
1. The model's native tool-call format and chat template (already handled by native endpoints and
   the text-protocol fallback; out of scope here).
2. Argument meaning: exact-match `old_string`/`new_string` versus line ranges, absolute versus
   relative paths, 0- versus 1-based offsets. Most mistakes come from here.
3. Tool and argument names.

Asking a model which tools it was trained with does not work: it has no access to its training
data and makes up plausible names. Observed behaviour does work: which names and arguments the
model reaches for when they do not exist.

This task adds per-model *dialects*: alternative names, argument names and descriptions for the
same underlying tools. Every variant must win on 0411's offline A/B before it becomes a default.

## Acceptance Criteria
- **Probe signal.** 0408 friction stats also record, per model, the unknown tool names the model
  called and argument aliases that 0360 resolved (names only, capped, no values). `fm-cli agent
  stats` shows the most frequent ones. This is the evidence for a dialect.
- **Dialect definition.** A dialect maps a canonical tool to a presented name, presented argument
  names, and an optional description override. Dialects are declarative data (like 0386 tool
  packs), not code. Built-in: `canonical` (today's names). A `qwen-code` dialect is drafted
  from the Qwen Code source, with names and argument meanings verified against it (recorded in
  Implementation Notes with the source revision).
- **Only renames, no semantic changes.** Where a familiar tool has different argument meaning
  (e.g. 1-based lines), the dialect either maps the value explicitly in a tested adapter or leaves
  that tool out. A dialect never changes what a tool can do or the policy that applies to it:
  permission rules (0391/0404), footprints (0367) and friction stats all use the canonical name.
- **Selection.** The LLM profile chooses a dialect (default `canonical`). The registry advertises
  the dialect's names; incoming calls resolve presented names *and* canonical names, so a model
  that mixes them still works.
- **Evaluation.** A 0411 run compares `canonical` and the dialect for the same model on the same
  recorded tasks, and reports success, turns and friction score. A dialect is suggested as a
  profile default only when it is not worse; the person applies it.
- Tests: name and argument mapping both ways; mixed canonical and presented calls in one turn;
  policy rules match canonical names under a dialect; an unknown name is still reported as
  unknown.
- `pnpm run lint`, `cargo nextest run -p fm-agent -p fm-application` pass; `pnpm api:check` clean
  if profile DTOs change.

## Implementation Notes
- Names are already dynamic (`Cow<'static, str>`, 0385); argument aliases exist
  (`argument_aliases` in `crates/fm-agent/src/tool.rs`, 0360). Prefer one renaming layer in
  `ToolRegistry` over touching every tool.
- Current canonical names include `read_file`, `write_file`, `edit_file`, `list_dir`, `glob`,
  `grep`, `exec`/`run_command`, `web_fetch`, `todos`. Qwen Code names to verify include
  `read_file`, `write_file`, `replace`, `run_shell_command`, `search_file_content`, `glob`,
  `list_directory`, `web_fetch`, `todo_write`.
- The edit tool is the most likely place for differences in meaning; compare it first.
- Keep dialect data in `fm-agent` (layer 0) and dialect selection in `fm-application`'s
  `llm_profiles`.
- Out of scope: learning dialects automatically. The probe signal informs a person who writes or
  edits a dialect.

## Agent Notes
- 2026-12-09 claude: drafted from the discussion on fitting the harness to a model's training
  harness.
- 2026-12-24 claude: `crates/fm-agent/src/dialect.rs` with data in `src/dialects/qwen-code.json`;
  the registry renames, so parsed calls stay canonical (policy, footprints, hooks, statistics).
  Hosts apply `Dialect::present` to history for native endpoints (`agent_host/turn_host.rs`).
  LLM profile field `toolDialect` (Settings dropdown; chat, terminal and headless use the chat
  role's profile).
  Qwen Code names read at QwenLM/qwen-code `647538cff35e18dcdda22cc4ff81b9e871e86c07`
  (`packages/core/src/tools`): `write_file` (`file_path`), `edit`
  (`file_path`, `old_string`, `new_string`), `list_directory`, `run_shell_command`
  (`description`, `is_background`). Left out, as their meaning differs: `grep_search` (regex
  rules), shell `timeout` (ms), `todo_write` (fields), `read_file` (`offset` is lines there, bytes
  here), terminal `run_command`. Qwen Code takes absolute paths, ours are relative: our own
  descriptions say so. The A/B comparison on a live Qwen model has not been run, so the
  default stays `canonical`; the sendril CLI has no dialect setting.
- 2026-12-24 claude (review fixes): a presented name a registered tool already has is not used;
  chat history, sub-agents and over-limit calls follow the dialect. Still canonical: argument
  names in schema and edit error messages.
