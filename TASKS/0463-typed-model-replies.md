# 0463 Typed model replies: native tool calls never pass through text

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review
  (`docs/evaluations/fm-agent-harness-comparison-2026-12-19.md`).
