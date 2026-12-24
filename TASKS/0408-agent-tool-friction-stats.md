# 0408 Agent tool friction statistics

Status: done
Priority: medium
Subsystem: backend, agent, cli
Depends on: none

## Context
First step of a self-improving agent harness (idea 1 of 4; see 0409, 0410, 0411). Before the
agent can improve itself, the harness should measure where turns lose time, without an LLM.
Every turn already produces the needed signals: the argument aliases and JSON repair (0360),
schema rejections (0369), tool errors, policy denials (0391), denials by the person, loop stops,
and identical calls repeated back to back. Today these signals disappear when the turn ends.

Aggregated per tool, these signals show which tool descriptions, schemas or error texts need
work. The most common fix is an error message that tells the model the correct call. This task
measures and reports; editing descriptions remains a manual, reviewed step.

## Acceptance Criteria
- `fm-agent` defines a neutral `TurnSignal` enum, emitted by the loop for each call. Variants:
  `Ok`, `Repaired { kind }` (alias, json), `SchemaRejected`, `ToolError`, `PolicyDenied`,
  `PersonDenied`, `HookDenied`, `RepeatedCall` (same tool and arguments as the previous call).
  Each turn end also emits its `TurnEndInfo.kind`. Signals carry the tool name and an error
  *category*. They never carry arguments, results or file contents.
- An observer seam (a hook method or a field on the turn events of `AgentSession::run`,
  whichever 0405 makes thinner) receives the signals. Chat, terminal and `fm-cli` all report
  them through `AgentSession`, so all hosts stay equivalent.
- `fm-application` aggregates counts per tool and model profile into a small versioned JSON file
  under app data, behind a write-ahead rename, with a rolling window (default 30 days).
- A report ranks tools by friction (non-`Ok` share, with repeats and repairs weighted) and gives
  the top error categories for each tool. It is reachable from `fm-cli agent stats` and from an
  HTTP/Tauri endpoint with the same DTO (spec rule 9). A Settings → Assistant panel can follow
  later; it is not required here.
- One setting turns collection off. On by default, since the data is local and content-free.
- Tests: the loop emits the expected signals for a scripted turn with a repaired call, a schema
  rejection and a repeat; aggregation and the window roll; the report ordering.
- `pnpm run lint`, `cargo nextest run -p fm-agent -p fm-application` pass; `pnpm api:check` clean.

## Implementation Notes
- Signal sources: `schema_check.rs` (0369), alias/repair in `protocol`/`tool.rs` (0360), `policy.rs`
  `Verdict`, `hooks.rs` `BeforeTool::Deny`, approvals in `agent_host/approvals.rs`, loop control.
- Turn events and the ledger: `agent_host/session.rs`, `agent_host/ledger.rs` (0401),
  `agent_host/turn_report.rs`.
- Keep the enum in `fm-agent` (layer 0, no workspace deps). Storage and DTOs belong in
  `fm-application`, consistent with the capability-service rule (not in `FileManagerService`).
- Error category: use the tool error's variant name or a stable code, never the free-text message,
  which can quote paths.
- 0410 reuses the per-turn signal stream to find error-then-recovery moments, so design the
  stream for live use within a turn, not only for aggregates.

## Agent Notes
- 2026-12-07 claude: drafted from the self-improvement discussion (ideas: friction stats,
  learned permissions, lessons store, offline A/B eval → 0408–0411).
- 2026-12-07 claude (implementation, awaiting review):
  - fm-agent: new `signal.rs` (`TurnSignal`, `Repair`, `ToolFailure`); `TurnEvent::Signal` is the
    observer seam, emitted live in call order: `Repaired{alias|json}*`, `RepeatedCall`, then one
    outcome (`Ok`/`SchemaRejected`/`ToolError`/`PolicyDenied`/`PersonDenied`/`HookDenied`), and
    `TurnEnd{kind}` from `fire_turn_end`. Signals carry the tool's registered name (a made-up name is
    `unknown`) and a `&'static str` category, never arguments/results/messages. `ToolOutput` gained
    `failure: Option<ToolFailure>` (`ToolOutput::error` sets category `error`; `with_category`,
    `ToolOutcome::failure` set a specific one). `Typed::run` reports `Arguments(ArgumentError::category())`
    (new `Schema` variant split from `FieldNames`); unknown tool, hook, policy, person and sandbox-path
    refusals are categorised in the loop (`Refusal`). Alias repair = argument keys changed by
    `normalize_arguments`; json repair = `RawCall.repaired_json` (text calls and encoded argument
    strings) plus a `"repaired"` marker that the new `native_tool_call_line` writes for native calls
    (fm-llm `wire.rs` now uses it).
  - fm-application: `agent/friction.rs` (+ `friction/tests.rs`): versioned `agent-friction.json` in the
    settings directory, per UTC day > model > tool counts, read-merge-write with temp+rename per turn,
    30-day window, name/category caps, newer-version file left alone. Ranking: `score` = weighted
    (failure 1, repeat 1.5, repair 0.5, denial 0.25) per call; `non_ok_share` also reported; ties by
    calls then name. `AgentSession::run` collects the turn's signals and records them (so chat, terminal
    and `fm-cli` all count); model label comes from new `ChatGenerator::model_label` (the chat role's
    model name, `unknown` otherwise). Gate: new setting `agent_friction_stats` (default true) via
    `FileManagerService::friction_stats()`; `service/agent_friction.rs` holds the thin
    `agent_friction_report()`.
  - Surfaces: `fm-cli agent stats [--json] [--top N] [--config-dir]`; HTTP `GET /api/v1/agent/friction`
    (`getAgentFriction`) and Tauri `get_agent_friction`, one `AgentFrictionReportDto`; frontend client
    method on all three adapters, plus a Settings switch (en/nl/de/fr/es/it/pl/pt).
  - Limits: calls that interrupt the turn get no outcome signal (the host settles them later); a person
    declining a file-change approval inside a tool is not yet `PersonDenied`; most tool errors still use
    the generic `error` category (only argument, unknown-tool, hook/policy/person and path refusals are
    categorised); sub-agent turns and structured-output turns are not counted; no Settings report panel.

- 2026-12-07 claude (follow-up gaps; status unchanged):
  - Done: advisory file lock (`agent-friction.lock`, `fs2`, as `fm-settings` does) around the
    read-merge-write of `agent-friction.json`, with a multi-writer test.
  - Native JSON-repair marker: yes, it could leak. `native_tool_call_line` wrote `"repaired":"json"`
    into the `TOOL {...}` line, which the loop stores unchanged as `Message::Assistant.text`
    (persisted chat/terminal history; `render_text` sends it to text-protocol models). Fixed:
    the line now holds the endpoint's raw argument string when it was not valid JSON; the parser
    repairs it and sets `RawCall.repaired_json` itself. No marker field exists any more
    (`protocol.rs`, tests in `protocol/tests.rs`, `fm-llm/src/tests.rs`).
  - Not done, waits for the rebase onto `CallOutcome` (arch/agent-trajectory): typed error categories
    per tool (item 1), `PersonDenied` for declined in-tool file approvals (2), outcomes for
    interrupted calls (3), counting sub-agent turns (4; structured turns already emit `TurnEnd`
    through `fire_turn_end`, but no host runs one yet). A first draft of items 1-4 was reverted;
    a copy is in the session scratchpad only.
- 2026-12-08 claude (rebased onto 0412's `CallOutcome`): the loop no longer emits its own
  signals. `TurnEvent::Signal`, `ToolOutput.failure`, `ToolFailure` and `GENERIC_ERROR_CATEGORY`
  are gone; `CallReport` gained `repairs: Vec<Repair>` and `repeats_previous: bool`, and
  `TurnSignal::of_call(&CallReport)` derives the content-free signals (category = the outcome's
  stable name, e.g. `edit_no_match`, `unknown_tool`, `repeat_limit`). `AgentSession::run` adds
  `TurnEnd { kind }` from the new `TurnEnd::kind()`. `Denied` covers policy, hook and sandbox,
  so `hook_denied` was dropped from the counts and the DTO; `Declined` is `PersonDenied`, which
  closes the file-approval gap. Interrupted calls still have no outcome signal; skipped calls none.
  Headless runs (`fm-cli agent`, evaluations) do not count (`friction: None`), so eval traffic
  stays out of the device's statistics. The CLI report moved to `fm-cli agent-stats` because
  `fm-cli agent` is now a flat flag set (0413).
- 2026-12-24 claude (closed): probe signals for 0423 (`UnknownName`, `ArgumentAlias`; names only)
  are counted per model and day in `friction.rs` (at most 64 keys), reported as `probes` in the DTO
  and by `fm-cli agent-stats`. The ranking weights are now `sendril_agent::WEIGHT_*`, shared with
  0411. Every acceptance criterion holds (the command is `agent-stats`). Known limits, unchanged:
  interrupted calls have no outcome, sub-agent turns are not counted, no Settings report panel.
