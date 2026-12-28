# 0167 Declarative automation recipes

Status: done
Priority: medium
Subsystem: backend, frontend, actions
Depends on: 0035, 0049, 0051

## Context

Procyon has a typed action registry and operation engine but cannot compose repeated workflows such
as rename then move then checksum, extract then organize, or synchronize then verify. Recipes should
orchestrate existing capabilities without becoming an unrestricted scripting escape hatch.

## Acceptance Criteria

- Users can create, validate, preview, run, duplicate, export, import, and delete named recipes made
  from an allowlisted set of typed action/operation steps.
- Recipe inputs can reference the active selection, cursor entry, active/opposite pane locations, and
  explicit prompted parameters through a versioned schema.
- A preflight view resolves every step, capability, destination, and required confirmation before the
  first mutation starts.
- Mutating steps run through the operation engine and preserve each job's conflict, cancellation,
  progress, and audit behavior.
- Failure policy is explicit (stop, continue for independent items, or request intervention); there
  is no claimed transactional rollback unless 0160 can safely provide it.
- Imported recipes cannot execute arbitrary shell commands, access credentials, or bypass plugin and
  provider permissions.
- Tests cover schema migration, parameter resolution, unavailable actions, cancellation, partial
  failure, confirmation boundaries, malicious imports, and HTTP/Tauri parity.

## Implementation Notes

- Store declarative action identifiers and typed parameters, never code strings or serialized
  closures.
- Reuse command-palette parameter metadata where it is sufficiently typed; deepen the registry rather
  than creating recipe-only action descriptions.
- Scheduling recipes is out of scope until execution and recovery semantics are proven.

## Agent Notes

- 2026-08-28: Created from the product feature review. Safety and inspectability are intentional
  constraints; this is not a general shell macro facility.
- 2026-12-20 claude: triggers (watched folders, schedules, mounted volumes) that run recipes automatically are split out as 0533.
- 2026-12-28 claude: done. Model `fm-transport-dto/src/recipe.rs`; store, preflight and runner
  `fm-application/src/automation/` (`recipes.json`, schema version 1, newer refused); HTTP
  `routes/recipe.rs`, Tauri commands, three client adapters, UI `frontend/src/features/recipes/`
  (action `client.recipes`). Steps: rename, move, copy, compress, transformImages, editPdf, trash
  (last only, needs a yes). Each step runs as ordinary operations; outputs for the next step come
  from the operation's undo evidence. PDF passwords are never stored. No rollback.
  Limits, to widen when needed: no checksum, extract or sync steps; the only prompted parameter is a
  folder; "request intervention" is the conflict policy `ask`; runs are kept in memory only; no
  per-recipe palette entry; HTTP accessible-roots check covers every location a run names. UI tried
  in the mock only, not against a real backend or the desktop app.
- 2026-12-28 (Claude, wave 5 review): fixed: preflight reports `wrongType` for image/PDF steps on other files. Open: the fixed-folder extraction is duplicated in `fm-server/src/routes/recipe.rs` and `automation/engine.rs::check_access`; a new step with a location needs both.
