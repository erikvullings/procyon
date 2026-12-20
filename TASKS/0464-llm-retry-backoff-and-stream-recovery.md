# 0464 Retries, backoff and stream recovery for model calls

Status: done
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
- 2026-12-20 claude: implemented. `fm-llm/src/retry.rs`: `RetryPolicy` (4 attempts, 1 s base,
  30 s cap, 120 s budget; `delay_for` returns `None` when the server asks for more than the cap),
  `is_retryable_status`, `parse_retry_after` (`Retry-After` seconds or date, `x-ratelimit-reset-*`
  in seconds or `1m30s` units), and `Retries`, which decides and waits (a `select!` against the
  cancellation token). The policy and an observer are task-local, so every caller of the
  transport (chat, terminal, headless, side models) gets retries without a signature change;
  `without_retries` switches them off (the tool-calling probe uses it). The OpenAI path and the
  Ollama path are one `*_attempt` inside a loop; statuses 408/409/429/500/502/503/504/529 and
  connect errors (not TLS) retry; a stream that breaks or stalls after its first chunk retries
  once, and `RetryNotice.restart` says text was shown. Tests: unit tests, plus
  `retry/server_tests.rs` against a local TCP server (429 with `Retry-After: 2` waits about 2 s,
  400 not retried, a broken stream retried once, attempts exhausted gives the last error,
  cancellation during a refused-connection retry).
  `fm-agent`: `ReplySink` replaces the `on_delta` closure of `TurnHost::generate` (delta and
  `retrying`), `TurnEvent::Retrying`, `TurnEnd::CutOff`. A reply that ends `Length` with no calls is
  kept in the conversation, the model is told `CUT_OFF_NOTE`, once; a second cut-off ends the turn
  with `CutOff` (hosts map it to `ChatFailureDto::ReplyCutOff`, as before). fm-llm now hands a
  cut-off reply on as `finish: Length`; text-only callers still get `ReplyCutOff` as an error
  (`whole_text`). `AgentTurnHost` forwards retries from the call to the sink while it waits; the
  chat and terminal show them as a `progress` line ("Trying again in 2 s (attempt 2): ...").
  Also fixed a 0463 leftover: the tool-calling probe read `TOOL` lines from the text and now reads
  `calls`.
  Not done: raising `maximum_tokens` once instead of asking to continue; counting failed attempts
  in the usage ledger (a failed attempt reports no usage, so nothing to count); a "replace the
  text" event in the chat and terminal DTOs (streamed fragments are provisional and the final
  `Done` text replaces them, so only a status line was added; no DTO or openapi change).
