# 0401 Conversation ledger: per-conversation agent state injected, not global

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0396, 0397, 0398, 0400

## Context
Issue 1 of the 2026-12-06 architecture review. The todo board, checkpoint log, prompt token count,
tool limit and checkpoint directory of every conversation lived in five process-wide `OnceLock`
maps in `agent_host/plan_boards.rs`, keyed by a string no interface declared. The checkpoint
directory was "first call wins", so tests could not isolate it, and each map silently evicted
after 256 entries.

## Acceptance Criteria
- One `ConversationLedger` owns all of that state; no process-wide statics remain for it
- `FileManagerService` owns the ledger and hands it to every request through `AgentTooling`
- The checkpoint directory is a constructor argument (`persisting_in`); a second ledger on the same
  directory resumes the saved checkpoints
- Each test builds its own ledger and shares nothing with another

## Agent Notes
- `agent_host/plan_boards.rs` became `agent_host/ledger.rs`. Methods: `plan_board`,
  `checkpoint_log`, `changed_turns`, `save_checkpoints`, `forget` (checkpoints, file and tool
  limit), `limit_tools_for_next_turn`/`take_tool_limit`, `prompt_tokens`, `outgrew_window`.
- `AgentTooling`, `ChatTooling` and `TerminalHost` carry `ledger`; chat compaction takes
  `Option<&ConversationLedger>` (no tooling, no provider count, so never due by tokens).
- Behaviour change: deleting a conversation now also drops a pending tool limit.
- The 256-entry bound per kind is unchanged; making eviction explicit is left for when a
  conversation store owns the ledger entries.
