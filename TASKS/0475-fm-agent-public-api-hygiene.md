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

## Start here
- `crates/fm-agent/src/lib.rs` (root re-exports), `crates/fm-agent/src/turn.rs` (`TurnOptions`,
  `filter_result`), `crates/fm-agent/src/compact.rs`, `crates/fm-agent/src/lessons.rs`,
  `crates/fm-agent/src/exec.rs`.

## Steps
1. List every `pub use` in `crates/fm-agent/src/lib.rs` and every external use of each item
   (`grep -rn "fm_agent::<Item>" crates apps`). Save the list in Agent Notes.
2. Keep at the root only: tool/registry/turn/message/policy/pack types used by hosts. Move other items
   to module paths (`fm_agent::lessons::…`, `fm_agent::command_effects::…`, `fm_agent::compact::…`)
   and update callers.
3. Replace tuning constants used by hosts with option structs with `Default`:
   `CompactionOptions`, `LessonOptions`, `ExecLimits`. Keep the constants private.
4. Change `TurnOptions::filter_result` to `Option<Arc<dyn Fn(&str) -> String + Send + Sync>>`.
5. Add `#[non_exhaustive]` to public enums and to structs hosts don't construct.
6. Write crate-level docs in `lib.rs` showing three entry points: build a registry, implement
   `TurnHost`, call `run_turn`.

## Verify
- `cargo doc -p fm-agent --no-deps` with `RUSTDOCFLAGS="-D warnings"`
- `cargo nextest run --workspace`
- `pnpm run lint`

## Out of scope
- Splitting `command_effects` into its own crate (later, only if 0542 needs it).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
