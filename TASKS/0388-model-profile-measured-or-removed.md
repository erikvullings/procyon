# 0388 ModelProfile: ship measured profiles or remove the stub

Status: open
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
