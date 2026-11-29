# 0371 In-loop file approvals, shared by chat and terminal

Status: done
Priority: medium
Subsystem: backend, agent, frontend
Depends on: 0367, 0352, 0338, 0339

## Context

`edit_file` and `write_file` do not write: they end the turn with an interrupt, the terminal host
asks the person, writes, records the result and starts the turn again (`terminal_assist`). Three
consequences (found while closing 0367):

- Three edits in one reply cost three model round trips, and the second and third are answered
  "Not run". The footprints of 0367 never decide anything because no writing tool runs in the loop.
- `ToolOutput::changes` / `TurnEvent::FileChanged` have no real producer; the host builds the
  `FileChange` itself.
- Only the terminal can change files. The chat (0339) has the read-only registry, so the same
  question gets different behaviour depending on where it is asked.

The fix is to approve inside the turn: the writing tools run in the loop, ask the person through
one approval path and wait for the answer. The approval path is host-neutral, so the chat and the
terminal get identical behaviour (same tools, same limits, same grants, same approval card).

## Design

- `fm-agent`: a `FileChanges` capability on `ToolContext` (`edit(EditRequest)`, `create(name,
  content)`), each returning a `ToolOutput` that carries its `FileChange`. `edit_file` and
  `write_file` become ordinary tools in `fm-agent` that call it (and say changing files is off
  when it is missing). They declare a write footprint, so non-conflicting edits run together.
  `EditRequest` stays public; the interrupt variants for them go away.
- `fm-application` `agent_host`: `FolderChanges` implements `FileChanges` for one working folder:
  reads the file, works the edit out (`match_edit`), shows the diff through an `Approver`, writes
  through the VFS provider only if the file is unchanged since the diff (fingerprint), enforces
  the 0338 limits (names, `.md`/`.txt`, files and bytes per question). Approvals are asked one
  at a time even when edits run together.
- Grants (allow for this question / this session) and auto-approve live in `FolderChanges`' scope
  object, not in the terminal session, so both hosts use them.
- One approval protocol for both hosts: an `approval` event on the reply stream
  (`id`, kind `edit` | `create`, path, diff, added, removed, bytes) and one call
  `decide_approval(id, decision)` (`question` | `session` | `decline`) on the service, the HTTP
  routes, the Tauri commands and `FileManagerClient`. Cancelling or ending the request resolves
  open approvals as declined.
- Chat request gains `allow_file_writes` (like `allow_web`); the chat tab shows the same approval
  card the terminal shows and a setting turns it on. The terminal drops its request-boundary
  `edit_request` / `write_request` / `*_decision` fields and uses the event.

## Acceptance Criteria
- `edit_file` and `write_file` run in the turn loop; the model gets the same short result text as
  today, the host gets the `FileChange` through `TurnEvent::FileChanged` from `ToolOutput`.
- Several edits (or creates) in one reply cost one model round trip; edits of different files are
  approved one after another and written together or in order; edits of one file keep reply order.
- A file that changed after its diff was shown is not overwritten (as in 0352).
- Chat and terminal share one implementation: same tools, limits, grants and approval event.
  A chat turn can edit and create files after approval; without `allow_file_writes` the tools are
  not described and a call is answered "changing files is turned off".
- `decide_approval` exists on HTTP, Tauri and the mock client; declined or cancelled requests
  write nothing and the model is told so.
- Tests: three edits in one reply, one round trip; decline writes nothing; a changed file is not
  overwritten; chat and terminal produce the same approval event for the same call; grants stop
  asking.
- `pnpm run lint`, `pnpm api:check` (after regenerating) and the Rust and frontend suites pass.

## Implementation Notes
- Move `terminal_assist/edit.rs` (prepare/apply) and `write.rs` (`FileWriter`, limits) into
  `agent_host`; the terminal keeps only its session state and its own interrupts (notes, commands).
- Do not hold a lock across an approval wait; the registry is a map of oneshot senders.
- The terminal's saved sessions and `/resume` (0354) must not depend on the removed fields.

## Agent Notes
- 2026-11-29 claude: planned after 0367 review: that task's deviation (interrupting tools) means footprints and `ToolOutput::changes` have no real writer; this task supplies it and brings file changes to the chat.
- 2026-11-29 claude: done. `fm-agent`: `FileChanges` capability (`ToolContext::changes`), `edit_file`/`write_file` run in the loop and declare write footprints, `ToolContext::announce` -> `TurnEvent::Approval`, results carry `FileChange` -> `TurnEvent::FileChanged`. `agent_host`: `FolderChanges` (prepare/approve/apply, 0338 limits, fingerprint check), `ApprovalBroker` (oneshot per approval, owner-scoped decline), `Grants` shared by terminal sessions and chat conversations. Terminal lost its request-boundary `edit_request`/`write_request`/`*_decision` fields and interrupts; chat gained `allow_file_writes`, `approval` and `fileChanged` events. One answer path: `decide_file_approval` (service, `POST /api/v1/chat/file-approvals`, Tauri command, `FileManagerClient.decideFileApproval`, `TerminalClient.decideFileApproval`). Chat shows the same card and diff as the terminal; it follows the terminal's `terminalAllowFileWrites` setting (label now names both assistants).
- 2026-11-29 claude: notes: approvals are asked one at a time, in the order the calls reach the lock (calls on different files run together, so the card order can differ from the reply order); the step limit (24) now counts every reply of a question since approvals no longer end the request, so a question with very many writes needs several calls per reply.
- 2026-11-29 claude: follow-up: the chat has the terminal's auto-approve as a per-tab `Auto` switch next to the look-things-up switch (`ChatReplyRequestDto.auto_approve`, only with `allow_file_writes`); an answer must name the request that asked (`FileApprovalAnswerDto.owner`: chat request id or terminal session id), otherwise `decide_file_approval` ignores it; chat grants are forgotten when the conversation is deleted (the terminal's go with its session).
