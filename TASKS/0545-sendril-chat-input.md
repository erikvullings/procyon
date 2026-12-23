# 0545 sendril chat: line editing, history and Ctrl-C

Status: done
Priority: high
Subsystem: agent, cli
Depends on: none

## Context
`chat` reads with `read_line`: no history or arrow keys, one line per message, and Ctrl-C ends the whole chat.

## Acceptance Criteria
- Arrow-key editing and history (kept between chats).
- A message over several lines (a line ending in `\\` goes on; pasted text stays one message).
- Ctrl-C during a turn stops that turn and the chat goes on; at an empty prompt it says how to leave, twice leaves.
- Ctrl-C at an approval question declines and stops the turn, and no typed line is lost.

## Implementation Notes
`rustyline` (dependency agreed by the maintainer). `packaging/sendril/src/{chat.rs,approval.rs,session.rs}`.

## Agent Notes
- 2026-12-23 claude: created; part of `sendril` 0.3.0.
- 2026-12-23 claude: implemented (`input.rs`, `stop.rs`; plain lines when stdin or stderr is no
  terminal). A stopped turn has 2 s to end by itself, then is dropped. Live check at a terminal
  pending.
- 2026-12-23 claude: live check at a terminal (pty, fake local model): history, arrows, Tab, continuation, Ctrl-C during a
  turn and twice at the prompt. Not tried by hand, nor on Windows or Linux.
