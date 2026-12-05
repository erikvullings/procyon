# 0388 ModelProfile: ship measured profiles or remove the stub

Status: done
Priority: low
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0383. `ModelProfile::for_model` (`crates/fm-agent/src/turn.rs` ~147) ignores
its argument and returns the default ("The measured profile list is empty"). That is a speculative
abstraction (CLAUDE.md: no speculative abstractions).

## Acceptance Criteria
- Either a data-driven profile table backed by eval/cassette measurements (0360, 0366) for at least the models in use, or `for_model` removed and `ModelProfile` built by hosts only

## Implementation Notes
- Check 0360 Agent Notes for the original measurement plan.

## Agent Notes
- Created from the 2026-12-05 review; not started.
- 2026-12-05: Done — removed. 0360's evaluation (llama3.2:3b, granite4.2) found no setting that
  helps one model, so there is nothing to put in a table. `ModelProfile::for_model` is gone;
  `ModelProfile` stays as the host's knob (doc in `crates/fm-agent/src/turn.rs` says why the
  harness ships no per-model table). `agent_host::tool_calling` uses `ModelProfile::default()`;
  the now-unused `ChatGenerator::model_id` (trait default + `LlmProfileService` impl in
  `crates/fm-application/src/chat.rs`) was removed. `tests/endpoint_eval.rs` uses the default
  profile too. Reintroduce per-model profiles only with an eval run that shows the gain.
