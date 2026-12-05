# 0379 Move evaluation modules out of the production build

Status: open
Priority: low
Subsystem: backend, eval
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. `semantic_production_evaluation.rs` (2.7k), `knowledge_evaluation.rs`
(3.1k) and `semantic_evaluation.rs` are compiled into every fm-application build although they
serve evaluation/qualification runs.

## Acceptance Criteria
- Each module is either clearly required at runtime (documented in Agent Notes) or moved behind a cargo feature / into a dev or eval crate
- Release builds no longer compile unused evaluation code; CI still builds and runs the evaluations

## Implementation Notes
- Check who calls them (`rg semantic_production_evaluation`, hosts in `apps/*`, release preflight scripts) before moving.
- See docs/semantic-operations.md for the qualification flow.

## Agent Notes
- Created from the 2026-12-05 review; not started.
