# 0467 Compaction inside a turn instead of dropping tool results

Status: open
Priority: medium
Subsystem: backend, agent
Depends on: 0465

## Context
Compaction (0353, 0398) runs once, before a request (`chat.rs::compact_if_needed`,
`terminal_assist::compact_if_needed`). A turn may then take 24 steps with up to 8 calls each and
64 KiB per result. When that outgrows the budget, hosts fall back to `fit_messages`, which replaces
old results with `OMITTED_NOTE`. The model loses file contents it read a few steps ago and
re-reads them (a common cause of repeated calls), and the prompt prefix changes every step (0465).
Budgets are in bytes (`MAX_PROMPT_BYTES`) even where the provider reported its token count.

## Acceptance Criteria
- `run_turn` checks before each model call whether the conversation passed `COMPACT_AT_PERCENT`
  of the model's window (tokens from the last usage report, bytes only as a fallback) and asks the
  host to compact (`TurnHost::compact` with a default that does nothing, so simple hosts keep
  working).
- The compaction summary keeps what agents need to continue: commands run and their outcome, files
  changed, approaches that failed ("dead ends"), open todos from the `PlanBoard`. The newest
  exchanges and the current reply's results stay verbatim.
- Large tool results are compacted first (replace with "read `path` lines a–b: summary"), before
  whole exchanges are summarised.
- A compaction happens at most once per N steps; if it fails, fall back to the current dropping.
- `TurnEvent::Compacted { before, after }` reaches the UI; the ledger records the side-model cost.
- Tests: a 30-step cassette that exceeds the window compacts once and then keeps an append-only
  prefix; a failing side model falls back to dropping.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
