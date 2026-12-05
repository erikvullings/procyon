# 0384 Let tools own their capabilities instead of a fixed ToolContext

Status: done
Priority: high
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0383. `ToolContext` (`crates/fm-agent/src/tool.rs`) is a closed struct of ten
optional slots (`notes`, `files`, `documents`, `side_model`, `changes`, `source_gate`, `web`,
`progress`, `approvals`, plus `skills`). Every new capability (LSP, git, semantic search, exec)
means editing the core struct and every host that builds it.

## Acceptance Criteria
- A new capability can be added without editing `ToolContext`: either tools receive their dependencies at construction (`Arc<dyn …>`; registries are already built per request) or `ToolContext` gets a typed extension map (`get::<T>()`)
- Built-in tools migrated or left on the existing slots by a documented rule; the doc example in `lib.rs` updated
- Missing capability still yields a clear error for the model

## Implementation Notes
- Prefer construction-time injection; keep per-call items (`progress`, `approvals`, cancellation) in the context.
- Coordinate with 0381 so hosts build the context in one place.

## Agent Notes
- Done: `Extensions` (typed map, `with`/`get`) on `ToolContext.extensions`, read with `ctx.get::<T>()` or `ctx.require::<T>()` (a `MissingCapability` that becomes a clear error via `.outcome()`). Rule: the existing slots stay for capabilities of tools this crate ships (files, notes, skills, side model, changes, web, commands, sources, plus per-call progress/approvals); new capabilities use construction-time injection (`Arc<dyn …>` in the tool, installed by a `ToolPack`) or `Extensions`. `AgentTooling.extensions` carries them to the session context (hosts pass `None` today). Doc example in `lib.rs` added. Built-in tools were not migrated.
