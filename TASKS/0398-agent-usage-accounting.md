# 0398 Token usage and cost accounting for agent turns

Status: done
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
- Done, scoped to token counts (the person uses local models and does not want cost: no price table, no cost anywhere). `fm-agent/src/usage.rs`: `TokenUsage` (input/output/cached), `UsageReport`, `UsageTally`, `estimate_tokens`, `needs_compaction_by_tokens`. `TurnHost::take_usage()` (default none) is asked after every model call; `run_turn` emits `TurnEvent::Usage` (call + turn total; output-only estimate flagged `estimated` when the host reports nothing). `fm-llm` reads the provider's counts (OpenAI-compatible final chunk, now requested with `stream_options.include_usage`; Ollama `prompt_eval_count`/`eval_count`) into `ChatOutcome::Generated.usage`; `LlmProfileService::generate_role_counted` / `ChatGenerator::generate_for_role_counted` carry it to the chat and terminal hosts. Shown to the person: after every agent turn one step line, e.g. `Tokens: 12,340 in (5,000 cached), 410 out; 3 model calls, context up to 7,240`. It is an ordinary step, so it shows in chat and terminal with no UI change and is saved with the reply's steps (history shows where context went, which is the input for new tools). Not shown when the endpoint reports nothing. A call's reported input is remembered per conversation/session, and chat/terminal compaction also runs when it exceeds 80% of the model's context window (`compact_when`). There is no live meter: the frontend files were uncommitted work, and the terminal's hand-written event union would print an unknown event kind, so no new event kinds were added. Limits: Anthropic-native endpoints and non-agent generation paths report no usage; counts are per turn, not summed per conversation; not verified against a live endpoint. Servers that reject `stream_options` would now fail chat requests (none known).
