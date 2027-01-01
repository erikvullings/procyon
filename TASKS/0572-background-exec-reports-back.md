# 0572 Background exec results report back to the model

Status: done
Priority: medium
Subsystem: agent
Depends on: none

## Context
Sendril's `exec` with `background: true` starts a process the model reads with `process_output`
and stops with `process_stop`. Nothing pushes what it printed or how it ended into the
conversation. If the model does not poll, a finished command's result is never seen. Only
sub-agent `task`s report back automatically: `packaging/sendril/src/background.rs` (`Finished`,
`take_finished`, `undelivered`) and `session.rs` `with_reports`, which prepends finished reports to
the person's next message.

Verified by reading the code, not by a live run: `crates/fm-agent/src/exec.rs` (`CommandRunner`
has only `run`, `output`, `stop`; `process_output` is the only read path),
`packaging/sendril/src/commands.rs` (`keep_in_background`, `Background` map, 256 KiB unread cap).

## Acceptance Criteria
- When a background process exits, its final output and exit status reach the model before its
  next step, without the model calling `process_output`.
- A process still running gets no notice; a finished one is reported once, never twice.
- Output is bounded the same way as `process_output` today (256 KiB unread, cut notice).
- Hosts without a steering channel (the app's agent host, the CLI with piped input) still get the
  result: on their next tool reply or next turn.
- Unit tests in `fm-agent` (runner reports exit once) and in `packaging/sendril` (notice is
  delivered at the next step; no duplicate after `process_output`).

## Implementation Notes
- Delivery point: the turn loop already accepts steering messages between tool rounds (0355,
  `packaging/sendril/src/steer.rs`, `Working::for_lead`/`since`). Push a finished-process notice
  through that path rather than a new channel.
- Keep the notice in `fm-agent` as a host-neutral type: `CommandRunner::finished()` returns
  processes that ended and were not yet reported; the turn loop calls it at each step boundary.
- Reporting marks a process as delivered so `process_output` after a notice returns the rest only.
- Do not auto-start anything; only report what the model itself started.
- Touches the host contract (`CommandRunner`), so a new method needs a default implementation to
  keep existing hosts compiling.

## Agent Notes
- 2026-12-31 claude: planned from the code trace in this session. Not started.
- 2027-01-01 claude: implemented. `CommandRunner::finished()` returns `FinishedProcess`es, each once;
  `run_turn` asks before every step and before it accepts a final answer, and gives the report as a
  `push_note` (bounded and filtered like a tool result), not as steering: `TurnEvent::Steered` is
  shown as the person's own message in the app. `TurnEvent::ProcessEnded` carries the step line and
  the trajectory note. At the step limit the answer stands and the report waits for the next turn.
- Sendril puts ends between turns ahead of the person's next message in the same message, as it does
  for sub-agent reports. A one-shot run still ends with the model's answer: a process that is
  running then is stopped, unreported; the tool description tells the model not to finish before
  a process its answer depends on.
- App host (`agent_host/exec.rs`): a reported process leaves the table, as it already did once
  `process_output` told of its end, so `process_output` then says there is no such process. Its
  own 32 KiB head/tail bound is unchanged. Nothing wakes an idle chat; the report comes with the
  next message. A chat reply that fails or is stopped is not kept, so what it was told is told
  again in the next one (`ProcessTable::forget_turn`).
- Fixed on the way in Sendril: after 256 KiB of output `process_output` returned nothing new (the
  read position did not move with the cut buffer), and a cut was not mentioned. `process_output`
  now also gives the exit status.
- Sendril's new process tests are Unix-only (shell syntax); the app's runs on Windows too, in CI.
