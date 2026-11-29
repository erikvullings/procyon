# 0368 Structured final answers from agent turns

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0341

## Context

Agent turns end with free text. Features that need a typed result (a classification, a search
query, a plan with fields) each parse their own JSON. 0326 (natural-language search) is one such
case and asks for a strict output schema validated in Rust, with nothing shown when it fails.
rig-core handles this once: a synthetic output tool carries the schema; when the model answers in
text instead, or calls the tool with missing or ill-typed fields, the loop reprompts with a
specific message; a JSON-from-prose fallback covers text-protocol endpoints. Adopt that in
`fm-agent` so 0326 and later features share one path.

## Acceptance Criteria
- `run_turn` (or a sibling entry point) accepts an optional output type `T: DeserializeOwned +
  JsonSchema`. The turn ends with `TurnEnd::Structured(T)` or a typed failure.
- Native endpoints: a synthetic output tool named `final_answer` (renamed on collision) with the
  schema of `T`. Its call ends the turn. Text-protocol endpoints: the schema is put in the prompt
  and the answer is read with a JSON extractor that accepts a bare object or one inside a fenced
  block.
- Reprompts, at most two per turn: text answer instead of the tool (ask for the tool), missing
  required fields (name them), wrong types (name the path and expected type).
- After the reprompt budget, the turn ends with a failure that carries the last problem; the host
  decides what to show. Nothing is shown unvalidated.
- Tool calls before the final answer still run normally; the output tool is never run as an
  ordinary tool and does not count toward `max_steps`.
- 0326 uses this path (its strict-schema and fallback requirements are met by it) rather than its
  own parser; 0326 is updated to depend on 0368 in the same change if it is then implemented.
- Tests with `ScriptedModel`: valid structured answer (native and text), text answer reprompted,
  missing field reprompted, budget exhausted, unknown extra fields rejected, collision renaming.
- `pnpm run lint` and the Rust suite pass.

## Implementation Notes
- Schema from `schemars` (already used for tool arguments; see `tool.rs` `schema_for`).
- Validation shares the argument checks from 0369 once that lands; until then use serde's
  `deny_unknown_fields` on the host type and report decode errors with their path.
- Policy text lives in `fm-agent` so it is reusable; the wording is English and goes through the
  same constants pattern as the nudge in `turn.rs`.

## Agent Notes
- 2026-11-29 claude: planned from the rig-core comparison (item 1). Overlaps 0326 (open).
- 2026-11-29 claude: Related: 0341 (message model used), 0326 (updated to depend on this), 0369 (validation shared once it lands).
- 2026-11-29 claude: done. `ToolRegistry::register_output::<T>()` registers the synthetic tool (`final_answer`; a taken name is an error and the host can pick another with `register_output_as`, instead of a hidden numbered fallback) and returns an `OutputHandle` (name, schema, `prompt()` for text endpoints). `run_structured_turn::<T>` shares one driver with `run_turn` and returns `StructuredEnd::{Structured(T), Invalid{problem}, Other(TurnEnd)}` (a sibling type rather than a variant of `TurnEnd`, which would have forced a type parameter on every existing host). Reprompts: `TurnOptions::structured_reprompts` (default 2) for a text answer, a missing field, a wrong type or an unknown field; they and the final answer do not count toward `max_steps`. Calls before the answer in the same reply run; calls after it get "not run". Validation is the 0369 checker plus serde decode into `T`. The JSON extractor accepts a bare object or a fenced block.
- 2026-11-29 claude: 0326 already lists 0368 as a dependency; it is not implemented, so nothing else to change there.
