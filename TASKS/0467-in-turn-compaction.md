# 0467 Compaction inside a turn instead of dropping tool results

Status: done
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

## Start here
- `crates/fm-agent/src/compact.rs`: `needs_compaction`, `compaction_due`, `compaction_cut`, `compact`,
  `compact_when`.
- `crates/fm-agent/src/turn.rs`: `TurnHost` (add `compact`), `drive` (call it before `generate`).
- Current callers: `compact_if_needed` in `crates/fm-application/src/agent/chat.rs` (~611) and
  `crates/fm-application/src/agent/terminal_assist/mod.rs` (~678).

## Steps
1. Add to `TurnHost`: `async fn compact(&mut self, reason: CompactReason) -> Result<Option<Compacted>,
   Self::Error> { Ok(None) }` (default does nothing). `Compacted { before_tokens, after_tokens }`.
2. In `drive`, before each `generate` (not before the first), if the last reported input tokens are
   above `COMPACT_AT_PERCENT` of the model window (window from `TurnOptions::context_window`, new
   field, `None` = use byte budget), call `host.compact(...)`. At most once every 4 steps.
3. Implement `compact` once in the shared host (0473) using `compact.rs`: first replace tool results
   older than the last 2 exchanges and larger than 4 KiB with
   `"[read <path> lines a–b: <one-line summary>]"`; if still over, summarise exchanges before the cut
   with the side model.
4. Change the summary prompt in `compact.rs` to require these sections, in this order: Commands run
   and outcome; Files changed; Approaches that failed; Open todos (from the plan board); Facts still
   needed. Put the prompt text in a `const`.
5. Emit `TurnEvent::Compacted { before, after }`; record side-model usage in the ledger.
6. On side-model failure, log it and fall back to today's `fit_messages` behaviour.

## Verify
- A 30-step cassette test in `crates/fm-agent/src/turn/tests.rs`: compaction happens once, the prefix
  stays append-only afterwards (reuse the 0465 prefix assertion).
- `cargo nextest run -p fm-agent compact`
- `cargo nextest run -p fm-application agent`
- `pnpm run lint`

## Out of scope
- Changing compaction between requests (keep it as is).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented. `fm-agent`: `TurnHost::compact(CompactReason) -> Option<Compacted>`
  (default none), `TurnOptions::context_window` (tokens), `TurnEvent::Compacted { before, after }`.
  `drive` asks before every call but the first: with a window, only once the last call's input passed
  `COMPACT_AT_PERCENT` of it; without one, every call (the host judges by bytes). After a compaction
  it does not ask for 4 rounds. `compact::shrink_turn` does the work on the messages after the
  person's last message: results of replies older than the newest 2 and over 4 KiB become one line
  (`[Earlier result of read_file {"path":..}: <first line> ... N bytes left out; call it again ...]`,
  no model call); only if still over budget (or the provider's count says so and no result was cut)
  the older exchanges become one summary note written to `TURN_COMPACT_SYSTEM` (commands run,
  files changed, approaches that failed, open todos, facts still needed). The plan board lives in the
  system prompt, so the todos survive without being in the summary. `AgentTurnHost::compact` runs it
  through `ModelSideCalls` and the store's new `raw`/`budget`/`replace_tail` (chat: exchanges;
  terminal: turns after the pinned question); stores reset their `StablePrefix`, so the prefix
  changes once and then only grows. A failing side model is logged, remembered for the turn, and the
  old bounding (`StablePrefix` refit) takes over. Hosts show the event as a step line; the trajectory
  records it as a compaction. Tests: `turn::tests::a_long_turn_makes_room_once_and_then_only_grows`
  (30 steps, one compaction, append-only afterwards), `compact::tests` (stubs without a model,
  summary keeps the newest 2, failure is an error), `turn_host::tests` (host compaction, failure
  fallback). Not done: recording the side model's cost in the usage ledger (a text-only side call
  reports no usage); stubbing is by first line, not "lines a–b" (the tool result carries no range).
- 2026-12-21 claude: the host half of `TurnHost::compact` moved into `sendril_agent::compact::compact_turn` (+ `TurnCompaction`), so the `sendril` CLI (0543) shares it; `AgentTurnHost::compact` only maps the result to the store and keeps its failure flag. Behaviour is the same except that a summary which would not be smaller than the history is not applied (returns `None`).
