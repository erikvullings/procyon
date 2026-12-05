# 0398 Token usage and cost accounting for agent turns

Status: partial
Priority: medium
Subsystem: backend, agent, llm, frontend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. `run_turn` does not track tokens; compaction (`compact.rs`,
`COMPACT_AT_PERCENT`) is not driven by provider-reported counts, and the person sees no context
meter or cost.

## Acceptance Criteria
- `TurnHost::generate` can report usage (input/output/cached tokens) when the provider returns it; estimate otherwise
- Turn and conversation totals emitted as events; context-fill meter in chat/terminal
- Compaction triggers on real counts when available; optional per-profile price table for cost

## Implementation Notes
- Usage extraction belongs to the LLM transport (0377).

## Agent Notes
- Backend done; the UI meter and the price table are not, so status is `partial`. `fm-agent/src/usage.rs`: `TokenUsage` (input/output/cached), `UsageReport`, `estimate_tokens`, `needs_compaction_by_tokens` (same 80% threshold) and a `PriceTable::cost`. `TurnHost::take_usage()` (default none) is asked after every model call; `run_turn` emits `TurnEvent::Usage` with the call and the turn total, estimating only the output (bytes/4, flagged `estimated`, input 0) when the host reports nothing. `fm-llm` reads the provider's counts (OpenAI-compatible final chunk, now requested with `stream_options.include_usage`; Ollama `prompt_eval_count`/`eval_count`) into `ChatOutcome::Generated.usage`; `LlmProfileService::generate_role_counted` and `ChatGenerator::generate_for_role_counted` carry it to the chat and terminal hosts, which send it as `usage` events (`ChatReplyEventDto::Usage`, `TerminalAssistEventDto::Usage`; OpenAPI and client regenerated). A call's reported input is remembered per conversation/session (`plan_boards::prompt_tokens`) and chat/terminal compaction now also runs when it exceeds 80% of the model's context window (`compact_when`), not only on the byte estimate. Not done: (1) no context-fill meter or cost in the chat/terminal UI (the frontend files were uncommitted work, left alone); (2) the per-profile price table is not stored or exposed — `PriceTable` exists in `fm-agent` but nothing reads it; (3) usage is not saved with the conversation or summed per conversation; (4) non-agent generation paths and Anthropic-native endpoints are not covered (no usage extraction there); (5) not verified against a live endpoint. Servers that reject `stream_options` would now fail — none known.
