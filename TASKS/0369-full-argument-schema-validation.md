# 0369 Full JSON Schema validation of tool arguments

Status: done
Priority: low
Subsystem: backend, agent
Depends on: 0360

## Context

Tool arguments are checked for unknown and missing names (`check_argument_names`) and then
decoded by serde (`Typed::run`, `tool.rs`). Values that fit the decoder but break the schema
(a `minimum`, an enum member, a nested shape serde accepts loosely) reach the tool. rig-core
validates each call against the tool's JSON schema before running it and returns a uniform
refusal. Procyon's tools are few and mostly typed, so the gain is modest; this task is small and
should stay that way.

## Acceptance Criteria
- Before `run_typed`, each call's arguments are validated against `input_schema()`. A failure
  returns the same style of error as today (`invalid arguments for <tool>: <problem>`), naming the
  JSON path and the expected type or enum members.
- Validation runs after alias normalisation and JSON repair from 0360, so it sees the arguments
  the tool will get.
- Integral floats (`3.0` for an integer field) are accepted, as serde accepts them today.
- Only supported schema keywords are checked (types, required, enum, const, minimum/maximum,
  items, additionalProperties). Unsupported keywords are ignored and listed in a test, not
  silently assumed.
- If no validator crate is in the workspace, first check whether the existing `schemars` output
  is enough for a hand-written checker over these keywords; add a crate (e.g. `jsonschema`) only
  if that is larger than about 150 lines and is reviewed.
- Tests: wrong type, enum mismatch, out-of-range number, nested item error with path, alias then
  validate, integral float accepted.
- `pnpm run lint` and the Rust suite pass.

## Implementation Notes
- Validation point: `crates/fm-agent/src/tool.rs` `Typed::run`, after `normalize_arguments`.
- `crates/fm-agent/src/registry.rs` holds `check_argument_names` and `arguments_hint`; put the new
  checks beside them.

## Agent Notes
- 2026-11-29 claude: planned from the rig-core comparison (item 5). Low priority: the serde and
  name checks already catch most cases.
- 2026-11-29 claude: Related: 0360 (aliases and repair run before this check), 0368 (structured answers may reuse the validator), 0367 (argument checks unaffected).
- 2026-11-29 claude: done. Hand-written checker in `fm-agent/src/schema_check.rs` (about 130 lines, no new crate): type, required, enum, const, minimum/maximum, items, properties, additionalProperties; `UNSUPPORTED_KEYWORDS` lists what is ignored (tested). It runs in `Typed::run` after alias normalisation. Optional fields may be null (serde reads them as absent).
- 2026-11-29 claude: correction to the task text: serde does not accept `3.0` for an integer field (it fails with "invalid type: floating point"). The check accepts whole floats, and `whole_floats_to_integers` converts them per the schema before decoding, so a call with `0.0` for `offset` now works where it failed before.
