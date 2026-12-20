# 0468 Start tools while the reply is still streaming

Status: done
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

## Start here
- `crates/fm-agent/src/turn.rs`: `drive`, `run_calls`, `run_batch` (concurrency and footprint
  conflicts), `skipped_calls_message`.
- `crates/fm-agent/src/protocol.rs`: line-based parsing for the text protocol.
- `crates/fm-llm/src/wire.rs`: where native calls complete during streaming.

## Steps
1. Extend `on_delta` with a second callback `on_call(NativeCall)` (native) and, for the text protocol,
   detect complete `TOOL {...}` lines in `drive` from the streamed text (a line is complete when a
   newline follows a parsable JSON object).
2. Classify each complete call: read-only and no footprint conflict with running calls → spawn now
   into a `FuturesOrdered` bounded by `max_concurrent_calls`; anything needing permission or
   interrupting → queue, do not start.
3. Add `ModelProfile::stop_at_interrupt: bool` (default `true` for `ToolCalling::Text`, `false` for
   native). When true and an interrupting call is complete, cancel the generation stream.
4. After the stream ends, run the remaining queued calls exactly as today; push results in call
   order (await the ordered futures).
5. If generation fails or is cancelled, cancel started calls and push "not run" results for them.

## Verify
- Test: a scripted host streams three `read_file` lines 200 ms apart; assert the first read started
  before the stream ended (timestamps in a fake tool).
- Test: an interrupting call stops generation when `stop_at_interrupt` is true.
- `cargo nextest run -p fm-agent`
- `pnpm run lint`

## Out of scope
- Starting calls that need approval early.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented for the text protocol. `turn/early.rs`: `LoopSink` tells the loop of
  each complete `TOOL` line; `drive` waits for the reply and for those lines at the same time
  (`select` over the reply, the line channel and the early calls). A line whose tool is read-only,
  does not ask the person, is allowed by the policy (or there is none), has a footprint that does not
  conflict with the early calls already running, and fits `max_concurrent_calls`, starts at once
  through `run_permitted`. When the reply is complete it is parsed as always; `Early::finish` hands
  back the outcomes whose (name, arguments) equal the final call at that position, `run_calls` takes
  them instead of running again, so results are pushed in call order and the conversation equals
  the one without early starts (test: `early_calls_leave_the_conversation_as_it_was_without_them`).
  A line the final parse does not read the same way just runs again. A reply that restarts after a
  retry drops the early calls. `ModelProfile::stop_at_interrupt` (default true): a complete call
  whose tool `asks_person()` and that the policy does not allow ends the reply there (the generate
  future is dropped, so the request is cancelled; the reply is the text through that line, usage
  estimated); if that call then did not stop the turn after all, the model gets
  `REPLY_ENDED_NOTE`. Early start is off with hooks (they may change or refuse a call) and in native
  mode; early calls run without progress reporting. Tests: three lines streamed 80 ms apart start the
  first call before the stream ends; a gate call ends the reply (`lines_sent == 2`); profile off
  writes it whole; hooks keep calls until the end.
  Not done: native calls (needs a per-call callback through `ChatGenerator`, the transport and
  `wire.rs`; the text path is where local models wait longest), progress lines of early calls,
  hooks.
