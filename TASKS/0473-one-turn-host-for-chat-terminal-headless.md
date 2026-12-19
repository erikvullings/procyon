# 0473 One TurnHost for chat, terminal and headless

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review. Do this before or together with 0463.
