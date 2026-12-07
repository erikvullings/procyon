# 0411 Offline A/B evaluation with replayed tool results

Status: open
Priority: low
Subsystem: backend, agent
Depends on: 0366

## Context
Idea 4 of the self-improvement set (0408–0411). It makes the paper's "change, rerun, keep it if
it is better" loop cheap and safe. 0366 cassettes replay *model* replies, which pins the model and
therefore cannot evaluate a changed prompt, skill, lesson or tool description: replay fails as
soon as the prompt differs. This task does the opposite: the model runs live and the *world*
(tool results) is replayed. A recorded task can then be run again against variants without
touching the filesystem or the network, and each variant gets a score.

## Acceptance Criteria
- A tool-result recording records each call of a turn: tool, normalised arguments, result,
  footprint. It sits beside the 0366 cassette, as a new cassette version or a sibling file. It
  uses the same `redact_secrets` refusal and opt-in env var, and is never on in hosts.
- A `ReplayWorld` registry wrapper answers a live model's calls from the recording. Exact match on
  tool + normalised arguments first, then a configurable loose match for read-only tools (same
  path, different range). An unmatched call returns a clear "not in recording" result and counts
  as a divergence. Mutating tools never run for real.
- An eval task is a recording plus a grader: a final-answer check (substring, regex, or 0368
  schema) and/or expected file changes (`FileChange` set, 0367), plus budgets (steps, tokens).
- A runner (test-harness binary or `fm-cli agent eval`, opt-in, like `endpoint_eval.rs`) runs N
  repetitions of each task for a baseline and one or more variants. A variant overrides any of:
  system prompt, a tool description, a skill set, an active lesson set (0410). The runner reports
  pass rate, steps, tokens and divergences per variant, with the difference from baseline.
- A "keep if not worse" helper: a variant is accepted when its pass rate is ≥ baseline and its
  mean steps/tokens are no worse by more than a tolerance. 0410 can call it to promote a
  `proposed` lesson.
- Tests: recording round trip; replay of an exact and a loose match; a divergence is counted; a
  mutating tool is never executed; the grader and the accept rule on scripted runs (use
  `ScriptedModel` as the "live" model in unit tests).
- `pnpm run lint` and `cargo nextest run -p fm-agent` pass.

## Implementation Notes
- Reuse `crates/fm-agent/src/cassette.rs` (`Recorder`, versioning, redaction refusal),
  `crates/fm-agent/tests/endpoint_eval.rs`, `ToolRegistry` and `footprint.rs`, and the 0360 eval
  suite.
- Real evaluation needs a live endpoint, so it stays outside CI. CI only runs the unit tests with
  scripted models.
- Recordings contain file contents. They stay local and uncommitted unless they are small,
  redacted and reviewed (same rule as 0366).
- Non-determinism: report variance (N ≥ 3) and do not accept a variant on a single run.

## Agent Notes
- 2026-12-07 claude: drafted from the self-improvement discussion (see 0408 Agent Notes).
  Priority low ("perhaps" in the request); worth it once 0410 produces lessons to gate.
