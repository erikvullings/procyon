# 0408 Agent tool friction statistics

Status: open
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
