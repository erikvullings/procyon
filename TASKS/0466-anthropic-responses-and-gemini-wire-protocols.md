# 0466 Anthropic Messages, OpenAI Responses and Gemini wire protocols

Status: done
Priority: medium
Subsystem: backend, llm, settings
Depends on: 0463

## Context
`fm-llm` speaks OpenAI-compatible chat completions and Ollama's `/api/chat`. Anthropic models are
reachable only through an OpenAI-compatible gateway, which loses thinking blocks, prompt caching
and accurate usage. OpenAI's reasoning models are best used through the Responses API (encrypted
reasoning items carried between calls). MiniMax Code supports `anthropic-messages`,
`openai-completions`, `openai-responses` and `google-generative-ai`, plus multi-key rotation.

## Acceptance Criteria
- A `WireProtocol` enum on LLM profiles: `OpenAiChat` (today), `Ollama` (today),
  `AnthropicMessages`, `OpenAiResponses`, `Gemini`. Profiles migrate to `OpenAiChat`/`Ollama`.
- Each protocol maps the provider-neutral conversation (with 0463's reasoning and native calls),
  streams deltas, reports usage including cache reads/writes, and maps errors to `LlmError`.
- Anthropic: thinking blocks with signatures replayed within a turn; `cache_control` breakpoints
  from 0465; images in user messages and tool results.
- Responses: reasoning items carried between steps of a turn; `previous_response_id` optional.
- Probe (`llm_profiles/probe.rs`) detects the protocol from the URL where unambiguous and tests
  native tool calls per protocol.
- Contract tests per protocol with recorded fixtures; no live network in CI.

## Implementation Notes
- Keep consent and host policy unchanged: the protocol is a property of a profile the person saved.
- Optional: several API keys per profile, rotated on 429 (works with 0464).

## Start here
- `crates/fm-llm/src/request.rs`: request building and provider selection.
- `crates/fm-llm/src/wire.rs`: OpenAI-compatible parsing (model for the new modules).
- `crates/fm-llm/src/transport.rs`: streaming.
- `crates/fm-application/src/agent/llm_profiles/`: saved profiles and `probe.rs`.
- Profile DTOs: `crates/fm-transport-dto/src/` (search `LlmProfile`), regenerate the client after.

## Steps
One PR per protocol, in this order: Anthropic Messages, OpenAI Responses, Gemini.
1. Add `pub enum WireProtocol { OpenAiChat, Ollama, AnthropicMessages, OpenAiResponses, Gemini }` to
   the profile model with a settings migration that sets existing profiles to `OpenAiChat` or
   `Ollama` from their current kind.
2. Create `crates/fm-llm/src/wire_anthropic.rs` with `fn build_request(&ProviderNeutralRequest) ->
   serde_json::Value` and `fn parse_event(&str) -> Vec<WireEvent>` for SSE events
   (`message_start`, `content_block_start/delta/stop`, `message_delta`, `message_stop`). Map text,
   `tool_use` (→ `NativeCall`), `thinking` with `signature` (→ `Reasoning.provider_payload`) and
   usage (`cache_read_input_tokens` → `cached`).
3. Add `cache_control: {"type":"ephemeral"}` on the system prompt block, the last tool, and the last
   compaction summary message.
4. Unit-test with recorded SSE fixtures under `crates/fm-llm/tests/fixtures/anthropic/`.
5. Repeat 2–4 for Responses (`wire_responses.rs`: `response.output_text.delta`,
   `response.function_call_arguments.delta`, reasoning items replayed as input items) and Gemini
   (`wire_gemini.rs`: `streamGenerateContent`, `functionCall` parts).
6. Probe: detect the protocol from the base URL (`api.anthropic.com` → Anthropic,
   `generativelanguage.googleapis.com` → Gemini); otherwise keep the person's choice.
7. Settings UI: a protocol dropdown in the LLM profile editor
   (`frontend/src/features/settings/llm-profile-management.ts`).

## Verify
- `cargo nextest run -p fm-llm`
- `pnpm api:export && pnpm api:generate && pnpm api:check` (profile DTO changed)
- `pnpm --dir frontend exec vitest run src/features/settings`
- `pnpm run lint`

## Decisions
- Key rotation is not part of this task.
- No live network in tests; fixtures only.

## Out of scope
- Image generation, embeddings, batch APIs.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: done. `WireProtocol` lives in `fm-llm` (`protocol.rs`), is saved on profiles
  (`#[serde(default)]` = OpenAI chat, so old settings need no migration), crosses the DTO as
  `protocol` and has a dropdown in the profile editor (hidden for Ollama). The address decides when
  it names a protocol (`api.anthropic.com`, `generativelanguage.googleapis.com`), at save time.
  `wire_anthropic.rs`, `wire_responses.rs`, `wire_gemini.rs` each build the body and parse the full
  stream; one `native_attempt` in `transport.rs` serves all three with the same retry logic.
  Fixtures are hand-recorded to the documented event shapes (no live network).
  Anthropic: thinking + signatures replayed, `cache_control` on system, last tool and compaction
  summary, cache reads/writes in usage, images in tool results, header `x-api-key` +
  `anthropic-version`. Responses: stateless (`store: false`), reasoning items replayed with encrypted
  content, images follow a result as a user message. Gemini: made-up call ids, results matched by
  name, thought signatures kept in the reasoning payload.
  Gaps: no `previous_response_id`; model discovery (`/models`) is still OpenAI-shaped, so the model
  name is typed by hand for the vendor protocols; the tool-calling probe reuses the generic
  generation path (works per protocol, but has not been run against live endpoints); Gemini
  `functionCall` without args and parallel-call ordering are only fixture-tested.
- 2026-12-21 claude: model discovery follows the protocol: `models_list_url` (Anthropic
  `/v1/models?limit=1000` with `anthropic-version`, Responses `/v1/models`, Gemini
  `/v1beta/models?pageSize=1000` keeping models that support `generateContent`; names lose the
  `models/` prefix) and `model_list_ids`; the draft path no longer prefixes `Bearer` onto an
  Anthropic or Gemini key. Unit-tested on URLs and answers; not run against the real services.
  `previous_response_id` stays undone on purpose: the harness resends the whole conversation every
  step, which also works with stateless (zero-retention) accounts; a stateful chain would need the
  transport to remember ids across turns and a fallback when the server forgets them, for a saving
  of input tokens the cache already gives. Revisit with measured numbers.
- 2026-12-21 claude, review follow-up: (a) a cut-off Anthropic or Responses reply no longer returns
  its half-written tool calls (Gemini already dropped them); (b) an `error` event inside a vendor
  stream keeps its cause: overloaded, rate-limited and server errors are asked again, a refused
  request, a bad key or a missing model are not, and a Gemini prompt the safety filter refused is
  `LlmError::PromptBlocked`; (c) the three parsers share one `data:` loop (`vendor_stream.rs`) and
  one `NativeProtocol` dispatch, with no `_ =>` arm; the key header and its value come from one
  function; (d) a protocol the person chose is never replaced by address detection: the save request
  carries an optional protocol and the editor offers "Automatic (from the address)" first; (e) the
  probe's path is tested per protocol through the real transport (a tool call comes back in each) and
  the retry of an in-stream error end to end. Gemini ids are positional (`call_N`), or the
  endpoint's own id when it sends one; results are paired by position and name, as Gemini does.
