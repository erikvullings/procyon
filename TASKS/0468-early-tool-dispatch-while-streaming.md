# 0468 Start tools while the reply is still streaming

Status: open
Priority: medium
Subsystem: backend, agent
Depends on: 0463

## Context
`drive` waits for the whole reply, then parses and runs its calls. Two latencies follow:
- Read-only calls (`read_file`, `grep`, `glob`) wait for the model to finish writing later calls
  and any closing prose. On local models that is seconds per step.
- When a call will interrupt (approval, `run_command`), everything the model writes after it is
  thrown away anyway (`skipped_calls_message`) and paid for.
gptme stops generation at the first complete tool use when the model cannot batch
(`break_on_tooluse`).

## Acceptance Criteria
- The streamer emits a call as soon as it is complete (a whole `TOOL` line in text mode, a closed
  native call). Read-only calls whose footprint does not conflict start immediately, within
  `max_concurrent_calls`.
- Calls that need permission or would interrupt are not started early; with
  `ModelProfile::stop_at_interrupt` (default on for text mode), generation is cancelled once such a
  call is complete, and later text is not requested.
- Results are still pushed in call order; the conversation is identical to today's for the same
  reply.
- A cancelled or failed generation cancels early-started calls and records "not run" results.
- Tests: a scripted host that streams three reads slowly shows the first read starting before the
  reply ends; an interrupting call stops generation.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
