# 0465 Cache-stable prompt prefix

Status: open
Priority: high
Subsystem: backend, agent, llm
Depends on: none

## Context
Local servers (llama.cpp, LM Studio, Ollama) reuse the KV cache of a matching prompt prefix;
hosted APIs discount cached prefixes. Procyon breaks the prefix in three places:
1. `compose_system_prompt` appends `skills.prompt_section(request)`, which ranks skills by the
   words of the current request. The system prompt, the very first tokens, changes with every
   request. Injected lessons (0410) do the same.
2. Inside a turn, hosts bound the prompt with `fit_messages` / `messages_within(budget)`, which
   drop the *oldest* tool results. Once a conversation is over budget, every step changes an early
   message, so every step re-processes almost the whole prompt. On a local 30B model at 30k tokens
   that is tens of seconds per step.
3. Text mode re-renders the whole history into one user message (`render_text`) each step; that is
   only cache-friendly while nothing earlier changes.
MiniMax Code reports cache-prefix reuse as a main source of its token savings.

## Acceptance Criteria
- The system prompt is identical for every request of a session with the same tools and skills
  catalogue. Request-dependent parts (ranked skills, lessons, hook notes) go into a message after
  the history, or into the user message of the request.
- Within a turn the prompt is append-only. When it must shrink, compaction (0467) replaces a prefix
  once and the new prefix then stays stable; no per-step dropping.
- Tool order and tool specs are deterministic (sorted, stable schema serialisation).
- A test asserts: two consecutive model calls of a turn share a byte-identical prefix up to the
  previous call's end, with and without the text protocol.
- Usage events report cached input tokens where the endpoint gives them (`cached` already exists
  in `TokenUsage`); the turn report shows the cache hit rate.
- Measure on one local model and one hosted model: time to first token and input-token cost per
  step before/after; record in `docs/evaluations/`.

## Implementation Notes
- With 0466, add Anthropic `cache_control` breakpoints (system, tools, last compaction summary).
- Related: 0398 (usage), 0410 (lessons injection point), 0467.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
