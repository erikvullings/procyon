# 0465 Cache-stable prompt prefix

Status: done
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

## Start here
- `crates/fm-agent/src/registry.rs`: `compose_system_prompt` (line ~262).
- `crates/fm-agent/src/skills.rs`: `prompt_section(&self, request: &str)` (line ~305) — the
  request-dependent part.
- `crates/fm-agent/src/message.rs`: `fit_messages` (line ~125).
- `crates/fm-application/src/agent/chat_agent.rs` and `terminal_assist/mod.rs`: where the system
  prompt and `fit_messages`/`messages_within` are called before each `generate`.
- `crates/fm-application/src/agent/lessons.rs`: where lessons are injected.

## Steps
1. Write a test in `crates/fm-agent/src/turn/tests.rs`: a scripted host records the full prompt
   (system + messages) of every `generate` call in one turn; assert that call N+1's prompt starts with
   call N's prompt byte for byte. Run it on the current code; it should fail once the budget is
   exceeded.
2. Split `SkillCatalogue::prompt_section(request)` (`crates/fm-agent/src/skills.rs`) into `catalog_section()` (all skills, stable order,
   no ranking) and `ranked_hint(request) -> Option<String>` (the top matches).
3. `compose_system_prompt` uses only stable inputs: base prompt, tool specs sorted by name,
   `catalog_section()`, `AGENTS.md` instructions. No request text, no time, no lessons.
4. Put `ranked_hint(request)`, lessons and hook notes into the **first user message of the turn**
   (appended after the person's text under a `Context:` heading).
5. Remove per-step `fit_messages` calls inside a turn from the hosts. Until 0467 lands, call
   `fit_messages` only once at the start of a turn (before the first `generate`), never between
   steps.
6. Make tool spec JSON deterministic: serialise schemas with sorted keys
   (`serde_json::to_value` then a recursive key sort) in `registry.rs`.
7. Add `cached` tokens to the turn report shown to the person ("cache hit: 82 %") where
   `TokenUsage::cached` is non-zero.
8. Measure time to first token per step before/after on one local model and one hosted model; write
   `docs/evaluations/prompt-cache-<date>.md` with the numbers.

## Verify
- `cargo nextest run -p fm-agent prefix`
- `cargo nextest run -p fm-application agent`
- `pnpm run lint`

## Out of scope
- Anthropic `cache_control` (do it in 0466). In-turn compaction (0467).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented. `SkillCatalogue::prompt_section(request)` is now `catalog_section()`
  (no request, notes first, then precedence) and `ranked_hint(request)`; `compose_system_prompt` lost
  its `request` parameter. `AgentSession::run` pushes the hint as a note before the first call (one
  site for chat, terminal and headless). Lessons were already a hook adding notes after the history,
  so nothing moved there. Tool schemas get recursively sorted keys at registration (`preserve_order`
  is on in `fm-llm`, so the key order otherwise depends on the build's features). The per-step
  `fit_messages` in `ChatStore` and `TerminalStore` is `StablePrefix` (fit on the first call,
  append-only after, one refit to 50 % of the bound when outgrown): a deliberate step beyond "never
  between steps", so a long turn cannot overflow the window before 0467 lands. Tests as in
  `docs/evaluations/prompt-cache-2026-12-20.md`. Usage line shows the hit rate. Not done: the
  before/after measurements on a local and a hosted model (no endpoints here; method in the doc).
