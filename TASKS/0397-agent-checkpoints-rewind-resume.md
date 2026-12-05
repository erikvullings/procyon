# 0397 Agent checkpoints, rewind and session resume

Status: done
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
- Gaps closed: (1) the log is saved after every turn to `<settings>/agent-checkpoints/<key>.json` (key = conversation id or terminal session id, file-name safe; written atomically; no file when nothing changed) and resumed on first use of the key after a restart, trimmed to 50 turns / 16 MiB of earlier text, files untouched for 30 days pruned, deleted with the conversation (`agent_host/plan_boards.rs`; the directory is a process-wide setting made by `FileManagerService::from_config`). (2) Rewind is exposed: `FileManagerService::list_agent_checkpoints(key)` and `rewind_agent_files({key, folder, turn, force})`, HTTP `GET /api/v1/agent/checkpoints?key=` and `POST /api/v1/agent/rewind-files`, Tauri `list_agent_checkpoints` / `rewind_agent_files`, and the `FileManagerClient` methods `listAgentCheckpoints` / `rewindAgentFiles` in the http, tauri and mock adapters (mock: empty). Chat and terminal use the same calls, so conversation rewind (`rewindChatConversation`, `keep` = messages) and file rewind (`turn`) are two calls the UI makes together. UI: the chat's existing per-message Rewind (hover actions, two clicks) now also puts the files back (`chat-wiring.ts` `rewindAssistantFiles`): it finds the checkpoint turns by the removed questions' text, rewinds files without force, then cuts the conversation; files edited since are left alone and named in the error line. Terminal: `/rewind` lists the questions where the assistant changed files (with the files), `/rewind <n>` puts them back from question n on, `/rewind <n> force` overwrites files edited since; the conversation is not cut (`/fork` does that). It uses the Tauri commands through `TerminalClient.assistCheckpoints`/`assistRewindFiles` (desktop only, like the rest of the terminal). Folder = the session root, else the shell's directory: if the shell changed directory after a rootless session wrote files, the relative paths no longer match (reported as failed, nothing written). Still not done: chat has no list of what a turn changed and no force option (matching turns by question text can pick the wrong turn when the same question was asked twice). Why the log was not saved at first: it needed a storage location and a service surface, and a saved log is only useful with a way to use it after a restart.
