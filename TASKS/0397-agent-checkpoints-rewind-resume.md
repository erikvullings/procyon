# 0397 Agent checkpoints, rewind and session resume

Status: partial
Priority: medium
Subsystem: backend, agent, frontend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. Every tool file change is already reported as `FileChange` (0367), and chat
conversations persist (0359), but there is no way to undo an agent's changes or rewind to an earlier
point, and resume lives in each host rather than the harness.

## Acceptance Criteria
- Checkpoint per turn: file contents before change + conversation position
- Rewind restores files (with conflict detection if changed since) and/or conversation to a checkpoint
- Harness-level session save/resume used by chat and terminal

## Implementation Notes
- Undo of file changes must not silently overwrite later user edits.

## Agent Notes
- Created from the 2026-12-05 review; not started.
- Backend core done; NOT fully done, so status is `partial`. Done: `fm-agent/src/checkpoint.rs` — `CheckpointLog` (one checkpoint per turn: question + `FileSnapshot`s holding the text before each change and a fingerprint of the text after; `FileChange::before_text` is the new host-only field), `rewind(log, files, turn, force)` over a `RewindFiles` trait. A file edited since the agent last wrote it is reported as a conflict and nothing is touched unless `force` (all-or-nothing, so later user edits are never silently overwritten); created files are removed, edited ones restored. The log is JSON (`to_json`/`from_json`) and never reuses turn numbers. `AgentSession::run` begins a checkpoint per turn and records every `FileChanged` event, for chat and terminal alike, in memory per conversation/terminal session (`plan_boards.rs`, 256 kept). `agent_host/rewind.rs` implements `RewindFiles` over the VFS providers (`rewind_changes`, `changed_turns`), tested against a temp folder.
- Not done: (1) no service method / DTO / HTTP / Tauri / UI exposes `rewind_changes` (it is `dead_code`-gated with an `expect`, remove when wired); (2) the log is not persisted to disk and nothing calls `from_json` yet, so a restart loses checkpoints; (3) conversation rewind already exists (`rewind_chat_conversation`), but is not linked to a checkpoint turn. Not verified with a live model.
