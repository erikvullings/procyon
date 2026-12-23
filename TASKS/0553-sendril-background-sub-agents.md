# 0553 sendril: talk to the coordinator while sub-agents work

Status: done
Priority: low
Subsystem: agent, cli
Depends on: 0552

## Context
A `task` call blocks the turn until it returns, so the person cannot talk to the coordinator while
executors work.

## Acceptance Criteria
- In chat, a sub-agent can be started in the background; the turn ends and the person can go on.
- Its result enters the conversation when it finishes, in a valid message order.
- `/tasks` lists running ones; one can be stopped without stopping the others or the chat.
- Its approval questions say which agent asks and never mix with what the person is typing.
- Leaving the chat stops them.

## Implementation Notes
- `packaging/sendril/src/session.rs`, `input.rs`, `approval.rs`, `stop.rs`. Largest piece of the
  roles work; needs a design first.

## Agent Notes
- 2026-12-23 claude: done. `background.rs`; the model starts one with `task` `background: true`
  (chat only). Reports are prefixed to the next message (a message of their own would make two
  user messages in a row). Approvals are queued: asked during a turn, else on Enter.
