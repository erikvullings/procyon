# 0466 Anthropic Messages, OpenAI Responses and Gemini wire protocols

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
