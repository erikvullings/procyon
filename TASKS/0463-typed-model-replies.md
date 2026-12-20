# 0463 Typed model replies: native tool calls never pass through text

Status: done
Priority: high
Subsystem: backend, agent, llm
Depends on: none

## Context
`TurnHost::generate` returns a `String`. For native endpoints `fm-llm` writes each streamed tool
call back as a `TOOL {"id":..,"name":..,"arguments":..}` line (`wire.rs::tool_call_line`,
`fm_agent::native_tool_call_line`), and `run_turn` parses the whole reply with the text-protocol
parser (`registry.parse_turn`). Consequences:
- **A `TOOL {..}` line the model writes in its prose runs as a call on a native endpoint too.**
  A model quoting a skill, a README or a fetched page that contains such a line executes it. The
  text protocol has to accept this; a native endpoint does not.
- Calls beyond `max_calls_per_reply` (8) are dropped without a result: `Message::prose` strips
  their lines, no record is pushed, the model never learns they did not run.
- Reasoning (`reasoning_content`, `reasoning`, thinking blocks) is detected (`reasoning_seen`) but
  not kept. Providers that expect it back within a tool-using turn (DeepSeek and Kimi thinking
  modes; Anthropic thinking blocks once 0466 lands) lose it or reject the request.
- The finish reason (`stop`, `length`, `tool_calls`) is reduced to `ReplyCutOff` or nothing, so the
  loop cannot tell "answered" from "stopped" (see 0471).

## Acceptance Criteria
- `generate` returns a `ModelReply { text, calls: Vec<NativeCall>, reasoning: Option<Reasoning>,
  finish: FinishReason, usage }` (or the host passes one through a new trait method; keep a shim
  for text-only hosts).
- In `ToolCalling::Native`, only `calls` run. Text is never parsed for calls. In
  `ToolCalling::Text`, parsing stays as it is.
- Every native call gets exactly one result. Calls over the per-reply limit get
  `NOT_RUN_RESULT`-style results that say why ("limit of N calls per reply").
- `Message::Assistant` gains `reasoning: Option<Reasoning>` (opaque provider payload + text).
  `fm-llm` replays it in the same turn where the provider needs it and drops it across turns where
  the provider says so. Saved sessions stay readable (serde default).
- Tests: a native reply whose prose contains a `TOOL {..}` line runs nothing from the prose; a reply
  with 10 native calls yields 8 runs and 2 "not run" results; reasoning round-trips in a cassette.

## Implementation Notes
- `native_tool_call_line` and `tool_call_line` disappear from the native path; keep them only for
  rendering saved history in text mode.
- Cassette format (`CASSETTE_VERSION`) must bump; old cassettes replay through the shim.
- Related: 0408 (friction stats should count dropped calls), 0466.

## Start here
- `crates/fm-agent/src/turn.rs`: `TurnHost::generate` (returns `String` today), `drive`, `run_calls`.
- `crates/fm-agent/src/registry.rs`: `ToolCalling`, `parse_turn` (text protocol parser).
- `crates/fm-agent/src/protocol.rs`: `tool_call_line`, `native_tool_call_line`, `parse_calls`.
- `crates/fm-agent/src/message.rs`: `Message::Assistant`, `Message::prose`.
- `crates/fm-llm/src/wire.rs`: streamed native calls written as text by `tool_call_line` (around
  line 553); `reasoning_seen`.
- Hosts to update: `crates/fm-application/src/agent/chat_agent.rs` (`ChatTurn`),
  `crates/fm-application/src/agent/terminal_assist/mod.rs` (`TerminalTurn`),
  `crates/fm-application/src/agent/headless.rs`, `crates/fm-agent/src/subagent.rs` (`Nested`),
  plus test hosts in `crates/fm-agent/src/turn/tests.rs` and `crates/fm-agent/src/cassette.rs`.

## Steps
Do 0473 first if it is not done; otherwise every host below changes separately.
1. Write the three failing tests from the acceptance criteria in `crates/fm-agent/src/turn/tests.rs` using a scripted host. Run them; they must fail for the reason described.
2. In `crates/fm-agent/src/turn.rs` add `pub struct ModelReply { pub text: String, pub calls:
   Vec<NativeCall>, pub reasoning: Option<Reasoning>, pub finish: FinishReason }`,
   `pub struct NativeCall { pub id: String, pub name: String, pub arguments: String }`,
   `pub enum FinishReason { Stop, Length, ToolCalls, Other(String) }` and
   `pub struct Reasoning { pub text: String, pub provider_payload: Option<serde_json::Value> }`.
   Export them from `lib.rs`.
3. Change `TurnHost::generate` to return `Result<ModelReply, Self::Error>`. Add a helper
   `ModelReply::text_only(text: String)` so text-only hosts change one line.
4. In `drive`: when `ToolCalling::Native`, build `ParsedCall`s from `reply.calls` (validate the
   arguments with the same schema path `parse_calls` uses) and never call `parse_turn`. When
   `ToolCalling::Text`, keep `parse_turn(&reply.text, …)`.
5. Calls beyond `max_calls_per_reply`: create a `ToolCallRecord` for each and push a result
   "Not run: the limit is N calls per reply; call it again in your next reply." Add this text as a
   `pub const NOT_RUN_LIMIT_RESULT` next to the existing not-run messages.
6. Add `reasoning: Option<Reasoning>` to `Message::Assistant` with `#[serde(default)]`; change
   `push_assistant` to take it. Keep it within a turn; drop it when a new user message starts a turn.
7. In `crates/fm-llm/src/wire.rs` collect native calls into `NativeCall` values instead of text lines,
   capture `reasoning_content`/`reasoning` deltas into `Reasoning`, and map `finish_reason`. Replay
   `reasoning` on assistant messages of the current turn for OpenAI-compatible endpoints that sent it.
8. Bump `CASSETTE_VERSION` in `crates/fm-agent/src/cassette.rs`; old cassettes load through
   `ModelReply::text_only`.
9. Update all hosts listed above; delete `native_tool_call_line` if nothing uses it any more.

## Verify
- `cargo nextest run -p fm-agent`
- `cargo nextest run -p fm-llm`
- `cargo nextest run -p fm-application agent`
- `pnpm run lint`

## Out of scope
- New wire protocols (0466). Early dispatch while streaming (0468). Changing the text protocol.

## Model guidance
Recommended: **stronger model**. Reason: changes the `TurnHost` contract for every host and the cassette format; subtle ordering bugs between native calls, results and reasoning replay.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review
  (`docs/evaluations/fm-agent-harness-comparison-2026-12-19.md`).
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented. `fm-agent/src/reply.rs`: `ModelReply { text, calls, reasoning,
  finish }`, `NativeCall`, `Reasoning`, `FinishReason`; usage stays on `take_usage` (no new method).
  `TurnHost::generate` returns `ModelReply`, `TurnHost::calling()` (default Text) says which mode
  the loop is in, `push_assistant` takes the reasoning. In Native mode `registry.parse_native`
  builds the calls from `reply.calls` and the text is never parsed; calls past
  `max_calls_per_reply` are recorded and answered with `not_run_limit_result(limit)`.
  `Message::Assistant.reasoning` (serde default); `render_text` appends call lines for a reply
  whose calls are not in its text. `fm-llm`: `wire.rs` collects `NativeCall`s, reasoning (with the
  field it came in) and the finish reason; `openai_generation_body` replays reasoning for the
  replies after the person's latest message only. `ChatOutcome::Generated` carries them;
  `ChatGenerator::generate_reply_for_role` is the new seam (default shim splits `TOOL` lines when
  the request had native tools, which fakes rely on); `LlmProfileService`, the direct generators,
  the cassette recorder/replayer and sub-agents override it. Cassette version 3 stores `calls`,
  `reasoning`, `finish`; older native cassettes read their `TOOL` lines back as calls
  (`Exchange::model_reply`).
  Left as is: `tool_call_line` in fm-llm is gone, but `native_tool_call_line` stays for
  `ModelReply::into_text` (callers of the older text methods) and the shim. Text-mode over-limit
  calls are still dropped silently (the criterion is native only). Friction counting of dropped
  calls (0408) is not done: the over-limit results are reported as `Skipped` calls.
  Not verified against a live provider; only fake streams and cassettes.
