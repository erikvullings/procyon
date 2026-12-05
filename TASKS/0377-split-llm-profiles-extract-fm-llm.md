# 0377 Split llm_profiles; extract transport and thinking into fm-llm

Status: done
Priority: high
Subsystem: backend, llm
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. `crates/fm-application/src/llm_profiles.rs` (7,233 lines, 3.6k code) does
five jobs: profile store + persistence (`LlmProfilesDocument`, `LlmProfileService` CRUD/roles),
the reqwest HTTP transport (`LlmProbeTransport`, `ReqwestLlmProbeTransport` ~lines 751–1280,
streaming), thinking-effort negotiation and caching (`ThinkingAttempt`, `thinking_attempts*`,
`model_thinking`, `learn_template`, `remember_thinking`), the tool-calling probe
(`schedule_tool_probe`, `probe_tool_calling`), and image requests. Chat, terminal, filing,
summaries and image generation all depend on it.

## Acceptance Criteria
- New crate `crates/fm-llm` (thiserror, no Axum/Tauri, passes `workspace_architecture` test) owning the provider-neutral request/response types, the HTTP transport and streaming, and thinking negotiation
- `llm_profiles` keeps only profiles, roles, consent/host policy and persistence, split into submodules (`store`, `roles`, `probe`, `thinking`) if still > ~1.5k lines
- fm-application call sites compile against the new crate; existing tests moved with their code
- `fm-agent` remains free of workspace dependencies (do not make it depend on fm-llm)

## Implementation Notes
- `llm_profiles/discovery.rs` already exists as a submodule — follow that pattern.
- Also check `image_generation_transport.rs` (1.6k) for reuse of the same transport.
- Read 0360–0362 Agent Notes (model profiles, thinking effort, learned templates).

## Agent Notes
- Created from the 2026-12-05 review.
- 2026-12-05 done (picked up as the prerequisite for 0378).
- **`crates/fm-llm`** (layer 1, above `fm-agent`; thiserror; no Axum/Tauri; added to
  `CRATE_LAYERS`): `request` (`LlmProbeRequest`, `LlmChatGeneration`, `ChatOutcome`, limits,
  capabilities, images), `transport` (`LlmProbeTransport` trait, `ReqwestLlmProbeTransport`,
  bounded/cancellable streaming, `read_bounded_body`), `wire` (OpenAI/Ollama bodies, stream and
  reply parsers, native calls -> `TOOL` lines, status mapping, `strip_reasoning`), `thinking`
  (`ThinkingEffort`/`ThinkingRequest`/`ThinkingAttempt`, `thinking_attempts_with` now takes a
  `ThinkingEndpoint { preset, model, reasoning_switch }` instead of a profile), `preset`
  (`LlmPreset`), `model_thinking` (catalogue JSON + chat-template analysis, moved with `git mv`),
  and `LlmError` (transport variants only).
- `fm-agent` unchanged: fm-llm depends on it for `Message`/`ToolSpec`, never the reverse.
- fm-llm declares serde_json `preserve_order`: tool-call lines keep `name` before `arguments`. In
  fm-application builds that feature already arrived transitively, so behaviour is unchanged; the
  crate now guarantees it on its own.
- **fm-application**: `LlmProfileError` keeps its variants and gains `From<LlmError>`; call sites
  import moved types from `fm_llm` directly (no re-exports). `model_thinking` there is now
  `pub use fm_llm::model_thinking::*` plus `learned` (persists through `SettingsStore`, so it stays
  out of fm-llm). `llm_profiles.rs` (7,233 -> 473 lines: data model, errors, construction) +
  `store`, `roles`, `endpoint`, `probe`, `generation`, `thinking`, `mapping`, existing `discovery`,
  and `tests.rs`. Children use `use super::*` like `discovery` did.
- Tests moved with their code: the wire/transport tests to `fm-llm/src/tests.rs` (fm-llm runs 34 incl. the
  catalogue/template tests), with three rewritten where they leaned on app types (status mapping
  asserted on `LlmError`; header check on the built request; template-switch body check split out
  of the app's catalogue test). `tightest` got its own app test.
- `image_generation_transport.rs` not merged: its own error type, bounds and `ImageProvider` seam
  are coupled to `image_generation`; the shared piece would be a bounded body read. Left for a
  follow-up if image generation moves.
- Verified: `cargo nextest run -p fm-llm -p fm-application -p fm-test-support` 1759/1759,
  `cargo check --workspace --all-targets`, clippy `-D warnings`, fmt, rustdoc (private) clean.
  Not run: Windows CI.
