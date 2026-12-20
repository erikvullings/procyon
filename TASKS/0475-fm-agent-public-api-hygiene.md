# 0475 fm-agent public API hygiene

Status: open
Priority: low
Subsystem: backend, agent
Depends on: none

## Context
`fm-agent` is meant to stay reusable (layer 0), but `lib.rs` re-exports about 250 items at the crate
root, many of them tuning constants (`MAX_ARGUMENT_CHARS`, `DEFAULT_MIN_USES`, `COMPACT_AT_PERCENT`,
...). Hosts reach for constants instead of options, and any rename is a breaking change. Large
self-contained parts (`command_effects`, `lessons`, `trajectory`, `cassette`) could stand alone.
`TurnOptions::filter_result` is a `fn` pointer, so it cannot capture state (e.g. per-session
redaction rules).

## Acceptance Criteria
- Root re-exports limited to the harness core (tool, registry, turn, message, policy, packs).
  Other items live under public modules (`fm_agent::lessons::...`, `fm_agent::command_effects::...`).
- Tuning constants move into `Default` impls of option structs (`CompactionOptions`,
  `LessonOptions`, `ExecLimits`); constants that are part of a contract stay public and documented.
- Public structs and enums that may grow get `#[non_exhaustive]` where hosts do not construct them.
- `filter_result` becomes `Option<Arc<dyn Fn(&str) -> String + Send + Sync>>`.
- `cargo doc -p fm-agent` builds without warnings; the crate-level docs show the three entry
  points.
- Optional: move `command_effects` into its own layer-0 crate (it has no dependency on the rest).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
