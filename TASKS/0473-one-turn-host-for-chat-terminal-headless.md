# 0473 One TurnHost for chat, terminal and headless

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: none

## Context
0381 unified the sessions in `agent_host`, but the turn hosts are still separate:
`chat_agent::ChatTurn`, `terminal_assist::TerminalTurn`, the headless host and `subagent::Nested`
each implement `generate` (prompt splitting, `generation_parts`, usage capture), `push_*`,
fitting (`fit_messages` vs `messages_within`) and compaction (`chat.rs::compact_if_needed` and
`terminal_assist::compact_if_needed` are near copies). `terminal_assist/mod.rs` is 3.6k lines and
`chat.rs` 2.7k. Every harness change (0463–0467) would otherwise land four times.

## Acceptance Criteria
- One `AgentTurnHost<S: ConversationStore>` in `agent_host` owns generation, usage, steering,
  fitting and compaction; chat and terminal provide only their store (conversation service vs
  `Sessions`) and their event mapping.
- One compaction entry point, used by chat, terminal and headless.
- `terminal_assist/mod.rs` and `chat.rs` each shrink by the moved code; no behaviour change (the
  existing end-to-end tests pass unchanged).

## Start here
- `crates/fm-application/src/agent/chat_agent.rs` (`ChatTurn`).
- `crates/fm-application/src/agent/terminal_assist/mod.rs` (`TerminalTurn`, `compact_if_needed` ~678).
- `crates/fm-application/src/agent/chat.rs` (`compact_if_needed` ~611).
- `crates/fm-application/src/agent/headless.rs`, `crates/fm-agent/src/subagent.rs` (`Nested`).
- `crates/fm-application/src/agent/agent_host/session.rs` (`AgentSession`, task 0381).

## Steps
1. List every method of `TurnHost` and, per host, whether its body is the same as another host's.
   Write the table into this task's Agent Notes before changing code.
2. Create `crates/fm-application/src/agent/agent_host/turn_host.rs` with
   `pub struct AgentTurnHost<S: ConversationStore>` holding the generation settings, usage capture,
   steering queue and budget. Define `trait ConversationStore { fn messages(&self) -> &[Message];
   fn push(&mut self, Message); fn persist(&mut self) -> Result<…>; }`.
3. Move the shared `generate`, `take_usage`, `take_steering` and fitting logic into it. Keep
   host-specific event mapping behind a small `trait TurnEventSink`.
4. Move one host at a time (chat first), running the tests after each move.
5. Merge the two `compact_if_needed` functions into one in `agent_host` and call it from both.
6. Delete the now-unused code.

## Verify
- After each host move: `cargo nextest run -p fm-application agent`
- `cargo nextest run -p fm-agent`
- `pnpm run lint`
- No test expectations change. If one has to, stop and note why in Agent Notes.

## Out of scope
- Behaviour changes of any kind. This is a pure refactor.

## Model guidance
Recommended: **stronger model**. Reason: refactor across four hosts with no behaviour change allowed; easy to break event ordering or persistence silently.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review. Do this before or together with 0463.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented. Host table (before): `generate` was the same request in
  `ChatTurn` and `TerminalTurn` (differences: images, cancellation token, store); `take_usage`
  identical; `push_*`/`is_cancelled`/`take_steering` were store access only; headless already used
  `ChatTurn`; `Nested` (fm-agent layer 0, string errors, no usage/steering) stays separate by
  design. Now `agent_host/turn_host.rs` has `AgentTurnHost<G, S: ConversationStore>` and
  `TurnSettings`; chat (`ChatStore`, also headless) and terminal (`TerminalStore`) supply only the
  store. `agent_host/compaction.rs` has the one `compact_if_needed` over `CompactableConversation`
  (`SavedChat`, `SessionCompaction`); the progress/step reporting and the failed-while-stopped
  rule live there. Tests unchanged except `chat_agent` tests, which read `turn.store`.
  Not met: headless does not compact today (it has no history to compact; it shares the host only),
  and `chat.rs`/`terminal_assist/mod.rs` did not shrink in lines (the two store adapters replaced
  the two copies); the duplicated logic is what went away.
