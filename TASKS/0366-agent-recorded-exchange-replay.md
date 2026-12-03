# 0366 Recorded model exchanges for offline agent tests

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0360

## Context

0360's evaluation suite replays hand-written or recorded replies through `ScriptedModel`, but the
recording step is not defined, so each failure found in the field becomes a hand-written script
that drifts from what the model actually sent. rig-core records each exchange as a serializable
`EffectRecord` (request, serving handler, answer) and replays it through a test-utils model, so a
captured run can be re-executed deterministically. Adopt the idea, not the crate: `fm-agent` stays
dependency-light.

## Acceptance Criteria
- A recorder in `fm-agent` wraps any `TurnHost` model: it writes each exchange (the messages sent,
  the reply text and native tool calls, the stream deltas' final text) to a JSON cassette file
  with a version field. No request headers, keys or endpoint URLs are written.
- Cassette text is passed through `redact_secrets` before it is written; the recorder refuses to
  write a cassette when redaction reports a secret it cannot remove.
- `ScriptedModel` can be built from a cassette, replaying replies in order and failing the test
  when the sent messages differ from the recorded ones (so a changed prompt or tool list is
  detected, not silently replayed).
- The existing 0360 eval fixtures are re-expressed as cassettes where that is simpler; hand-written
  scripts stay for malformed-call cases a real model would not produce.
- The recorder is opt-in through the endpoint-eval runner (`FM_AGENT_EVAL_RECORD=<dir>`), never on
  by default in hosts. Cassettes are not committed unless they are redacted and small.
- Tests: round trip of a native turn and a text-protocol turn; a changed prompt fails replay; a
  cassette with a secret-looking value is refused; cassette version mismatch is a clear error.
- `pnpm run lint` and `cargo nextest run -p fm-agent` pass.

## Implementation Notes
- Existing seams: `crates/fm-agent/tests/endpoint_eval.rs`, the `TurnHost` trait in `turn.rs`,
  `ScriptedModel` in `turn/tests.rs`, `redact_secrets` in `redact.rs`.
- Serialization with serde_json; no new dependency expected.

## Agent Notes
- 2026-11-29 claude: planned from the rig-core comparison (item 2).
- 2026-11-29 claude: Related: 0360 (eval suite; this extends it), 0369 (validation after this task's repair), 0367 and 0368 (see their notes).
- 2026-12-03 claude: done. `fm-agent` gains `cassette.rs`: `Cassette` (versioned JSON: `prompt` + exchanges of
  messages and reply), `Recorder<H>` (wraps any `TurnHost`, mirrors the loop's pushes from a seeded initial
  conversation), `ReplayHost` (public replay host) and `Cassette::difference`, which `ScriptedModel::from_cassette`
  (test double in `turn/tests.rs`) uses too. `FM_AGENT_EVAL_RECORD=<dir>` makes the endpoint eval write one
  cassette per model and task.
- Decisions: `redact_secrets` has no "could not remove" signal, so the recorder refuses a cassette whenever
  redaction would change its JSON (the file is never written, only the line is named), and replay compares the
  messages exactly as recorded. The native tool list is stored inside `prompt` (the eval appends it), so a changed
  tool list fails replay. The eval fixtures are live-endpoint runs with no scripted replies to convert, so none
  were re-expressed; hand-written scripts in `turn/tests.rs` stay.
- Known limits: a recorder mirrors the loop's pushes, so a host that trims or compacts the conversation before
  sending must seed and push what it really sends. No size cap is enforced; committing a cassette stays a
  manual, reviewed step.
