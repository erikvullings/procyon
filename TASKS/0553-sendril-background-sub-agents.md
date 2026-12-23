# 0553 sendril: talk to the coordinator while sub-agents work

Status: open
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
