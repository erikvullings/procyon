# 0471 Decide "keep going" from structure, not phrases

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
