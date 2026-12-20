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

## Start here
- `crates/fm-llm/src/transport.rs`: the reqwest send and streaming loop (idle timeout lives here).
- `crates/fm-llm/src/error.rs`: `LlmError` (has `ReplyCutOff`); `crates/fm-llm/src/profile_error.rs`.
- `crates/fm-llm/src/request.rs`: the request type each call builds.
- `crates/fm-agent/src/turn.rs`: `TurnEvent` (add `Retrying`), `drive` (continue after a cut-off).
- Frontend event display: search `frontend/src` for the existing `TurnEvent` mapping
  (`grep -rn "turnEvent\|TurnEvent" frontend/src --include=*.ts`).

## Steps
1. Add `crates/fm-llm/src/retry.rs` with `pub struct RetryPolicy { pub max_attempts: u32,
   pub base_delay: Duration, pub max_delay: Duration, pub total_budget: Duration }` and
   `Default` = 4 attempts, 1 s base, 30 s cap, 120 s budget. Add `fn delay_for(attempt, retry_after:
   Option<Duration>) -> Duration` (exponential with full jitter, capped; `Retry-After` wins if
   smaller than the cap).
2. Add `fn is_retryable_status(u16) -> bool` returning true for 408, 409, 429, 500, 502, 503, 504,
   529 only. Add `fn parse_retry_after(&HeaderMap) -> Option<Duration>` for seconds and HTTP dates,
   and `x-ratelimit-reset-requests`/`-tokens` in seconds.
3. Unit-test steps 1–2 in `retry.rs` (no network).
4. Wrap the send in `transport.rs`: retry on connection errors before the first byte and on
   retryable statuses. A stream that fails after deltas were emitted is retried once; before the
   retry, call a new `on_restart()` callback so the host clears the partial text.
5. Make every wait `tokio::select!` against the cancellation token, so cancel interrupts a backoff.
6. Add `TurnEvent::Retrying { attempt: u32, reason: String, wait_ms: u64 }` and emit it from the host
   wrapper; show it in the chat and terminal UI as a small status line.
7. In `drive`, when the reply's finish reason is `Length` (0463) or the error is `ReplyCutOff` and the
   reply had no tool call: push a note "Your reply was cut off; continue exactly where you stopped."
   and generate once more. A second cut-off fails as today.
8. Count each attempt in the usage ledger (0398) when the provider reported usage for it.

## Verify
- `cargo nextest run -p fm-llm retry`
- `cargo nextest run -p fm-llm` and `cargo nextest run -p fm-agent`
- Test with a fake transport (a local axum server in the test) returning 429 with `Retry-After: 2`,
  then 200: the request succeeds after about 2 s. A 400 is not retried.
- `pnpm run lint`

## Out of scope
- Multi-key rotation (0466). Circuit breakers across sessions.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
