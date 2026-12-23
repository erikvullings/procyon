# 0547 sendril run: piped input

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: none

## Context
`cat build.log | sendril run "why?"` ignores the log, and `run` needs a task argument.

## Acceptance Criteria
- Piped or redirected standard input is added to the task, marked as data; without a task argument it is the task.
- Bounded in size, with a note when cut.
- A terminal, `/dev/null` or a socket a harness leaves open is not read, so no run hangs waiting.

## Implementation Notes
`packaging/sendril/src/main.rs`.

## Agent Notes
- 2026-12-23 claude: created; part of `sendril` 0.3.0.
- 2026-12-23 claude: done (`piped.rs`, 64 KiB). Tried on macOS with a shell pipe and `</dev/null`.
  `chat` reads its messages from standard input as before. Windows not tried.
