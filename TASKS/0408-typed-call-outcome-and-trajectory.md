# 0408 Typed tool-call outcome and a neutral trajectory

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0398, 0405

## Context
Architecture review of 2026-12-06 (agent harness). `TurnEvent::Step(String)` was the only per-call
signal, a tool error was the `Error: ` text prefix, and `tests/endpoint_eval.rs` classified failures
by `starts_with("Error: invalid arguments")` and similar. Token usage appeared only inside the text
of a step line and `fm-cli agent --json` printed `steps: Vec<String>`. Nothing a host or an
evaluation could count, compare or export.

## Acceptance Criteria
- Every call the model makes ends with a typed `CallOutcome`; the model still gets the same text
- `TurnEvent::Call(CallReport)` is emitted per call (duration, result bytes, edit tier) beside the
  existing step line; hosts that ignore it behave as before and no DTO changes
- A layer-0 `trajectory` module builds a neutral record from `TurnEvent`s, writes it as JSON lines
  and exports Harbor ATIF v1.8
- `tests/endpoint_eval.rs` classifies by outcome, not by text prefix

## Implementation Notes
- `CallOutcome`: `Ok`, `Failed`, `InvalidArguments`, `UnknownTool`, `EditNoMatch`,
  `EditAmbiguous`, `Denied` (policy, hook, sandbox), `Declined` (the person said no), `Skipped`,
  `RepeatLimit`, `Interrupted`. `ToolOutput` carries `kind` and `edit_tier`; `ToolOutput::new` is
  `Ok`, `ToolOutput::error` is `Failed`, `error_of(kind, ..)` names the cause.
- Edits: `try_edits` returns a typed `EditsError`; `apply_edits` keeps its string error.
- ATIF follows <https://docs.harborframework.com/agents/atif> and the RFC; Procyon-only data
  (outcome, duration, edit tier, how the run ended) is in `extra`.

## Agent Notes
- Done: outcome type and event in `fm-agent` (`outcome.rs`, `turn.rs`), host mapping for edit
  failures, declined edits and applied-edit tiers in `agent_host/{edit,changes}.rs`, `TurnSink`
  gets default no-op `call` and `usage` methods (chat and terminal ignore them), `trajectory.rs` and
  `trajectory/atif.rs`, `endpoint_eval.rs` migrated (compiles; the test is `#[ignore]`d and was not
  run against a live endpoint).
- The ATIF document was checked against the RFC text by hand and by tests of its shape; it was NOT
  run through Harbor's own validator (`harbor.utils.trajectory_validator`).
- `Compaction` is a trajectory event the host adds (`TrajectoryRecorder::compaction`); the loop
  does not know about compaction, so nothing emits it automatically yet.
- Not done: chat and terminal do not store or show outcomes; showing them needs DTO/frontend work.
