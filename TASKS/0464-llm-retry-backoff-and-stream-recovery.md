# 0464 Retries, backoff and stream recovery for model calls

Status: open
Priority: high
Subsystem: backend, llm, agent
Depends on: none

## Context
`fm-llm` has no retry logic. A 429, a 502/503/529 from a gateway, a TLS reset or a stream that
stalls ends the agent turn with `ChatFailureDto::Unavailable`, and the work of earlier steps is only
kept because the conversation is saved. `LlmProfileError::ReplyCutOff` (output token limit) is a
hard failure too. On long agentic turns against hosted endpoints these are routine. MiniMax Code
has one retry budget that honours `Retry-After` and rate-limit reset headers, resumes interrupted
streams and retries turns that ran out of output budget while reasoning; gptme has `retry_policy`,
`circuit_breaker` and `recovery`.

## Acceptance Criteria
- A `RetryPolicy` in `fm-llm` (attempts, base delay, cap, jitter, total budget per turn), on by
  default for generation requests, off for probes.
- Retries: connection errors before the first byte; 408, 409, 429, 500, 502, 503, 504, 529. Honour
  `Retry-After` (seconds or HTTP date) and `x-ratelimit-reset-*` within the cap. Never retry 400,
  401, 403, 404, 422 (except the existing thinking-downgrade path).
- A stream that breaks after deltas were shown is retried once as a fresh request; the UI is told
  (`TurnEvent::Retrying { attempt, reason, wait }`) and the partial text is replaced, not
  duplicated.
- `ReplyCutOff` with no tool call: the loop asks once to continue (or raises `maximum_tokens` once
  where the endpoint allows it) before failing.
- Cancellation interrupts a backoff wait immediately.
- Tests with a fake transport: 429 with `Retry-After: 2` waits ~2 s; 400 is not retried; a broken
  stream is retried once; budget exhaustion surfaces the last error.

## Implementation Notes
- Keep it in `fm-llm` so chat, terminal, headless and side models (summaries, compaction) all get
  it. Respect consent and host policy: retries are the same request, not a new destination.
- Record attempts in the usage ledger (0398) so cost reporting stays true.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
