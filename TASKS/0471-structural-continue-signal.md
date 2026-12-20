# 0471 Decide "keep going" from structure, not phrases

Status: done
Priority: low
Subsystem: backend, agent
Depends on: 0463

## Context
`ContinueNudge` decides that a reply without calls only *announced* work with `PROMISES`, a list
of ~70 first-person phrases in eight languages, plus "ends with a colon". It misses other
phrasings and languages and misfires on quoted text. Better signals exist: the endpoint's finish
reason (0463), the `PlanBoard` (todos still `pending`/`in_progress`), and whether the reply
answers the request.

## Acceptance Criteria
- Order of signals: finish reason `length` ⇒ continue (0464); open todos on the plan board after a
  working turn ⇒ nudge naming the open items; otherwise the existing heuristic, kept only as a
  last resort and behind `ModelProfile`.
- Optional per-profile `complete` tool (as in gptme) the model calls to finish a multi-step task;
  when present, a reply without calls and without `complete` after tool work gets one nudge.
- Friction stats (0408) count nudges and whether they led to more calls, so the heuristic can be
  removed once the structural signals cover it.

## Start here
- `crates/fm-agent/src/turn.rs`: `ContinueNudge` (~145), `PROMISES` (~267).
- `crates/fm-agent/src/plan.rs`: `PlanBoard`.

## Steps
1. In `drive`, after a reply with no calls, decide in this order:
   a. `FinishReason::Length` → handled by 0464, stop here.
   b. The plan board has items `pending` or `in_progress` and this turn ran at least one tool →
      push the note "Open items: <list>. Continue with the next one, or say why you stopped."
   c. Otherwise use the existing `PROMISES` heuristic, only if `ModelProfile::phrase_nudge` is true
      (default true; set false for profiles whose friction stats show no benefit).
2. Add an optional `complete { summary }` tool (pack flag `complete_tool`, off by default). When the
   pack is on and tools ran this turn, a reply without calls and without `complete` gets one nudge.
3. Count nudges and whether calls followed, in the friction stats (0408).

## Verify
- Tests for a, b, c and the `complete` pack in `crates/fm-agent/src/turn/tests.rs`.
- `cargo nextest run -p fm-agent nudge`
- `pnpm run lint`

## Out of scope
- Deleting `PROMISES` (do that later, once the stats show it is unused).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented. In `drive`, a reply without calls after tool work is judged by
  `nudge_for`, in this order: (a) finish reason `Length` is handled earlier (0464); (b) items still
  `pending`/`in_progress` on the plan board (`PlanBoard::open_items`) give "Open items: a; b.
  Continue with the next one, or say why you stopped."; (c) with the `complete` tool registered
  (`CompletePack`, `PackPolicy::complete_tool`, off by default; wired in the session's packs but no
  setting turns it on yet) and not called, one nudge to call it or go on; (d) the `PROMISES`
  heuristic, only when `ModelProfile::phrase_nudge` (default true). All share `ContinueNudge::max`.
  `TurnEvent::Nudge { kind, followed }` is sent when a nudge is made and again when the next reply
  made calls; the session turns it into `TurnSignal::Nudged`/`NudgeFollowed`, which the friction
  stats (0408) count in the turn-end counts as `nudge:<kind>` and `nudge_followed:<kind>` (no DTO
  change; the report lists them with the turn ends). Tests: open todos named whatever the wording,
  no nudge without tool work, phrase list off, `complete` asked once and not when called,
  friction counts. Not done: a setting to turn on `complete_tool`; deleting `PROMISES` (out of scope).
