# 0377 Split llm_profiles; extract transport and thinking into fm-llm

Status: open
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
- Created from the 2026-12-05 review; not started.
