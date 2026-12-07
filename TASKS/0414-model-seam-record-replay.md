# 0414 Record and replay a whole agent session at the model-call seam

Status: done
Priority: medium
Subsystem: backend, agent, cli, testing
Depends on: 0366, 0412, 0413

## Context
Architecture review of 2026-12-06 (agent harness). The 0366 cassette records the main turn's
`generate` only (`Recorder`/`ReplayHost` wrap a `TurnHost`). A real session also reaches the model
through `ChatGenerator` for `summarize_file`, sub-agents and compaction, so a recorded run could not
be replayed without a model. Evaluation runs against a paid or slow model need to be repeatable
offline.

## Acceptance Criteria
- A recording and a replaying `ChatGenerator` adapter, keyed by role plus the request actually
  sent (system prompt, tool list, messages); replay covers side calls, sub-agents and compaction
- A request that matches no recorded exchange fails the run loudly, with an excerpt of where it
  differs from the closest recorded request
- The cassette format is extended and versioned (2); version 1 files still read; the
  `redact_secrets` refusal still applies
- `fm-cli agent --record FILE` and `--replay FILE`
- A test records a scripted multi-call session with a side call and replays it with no model:
  same answer, steps, usage and calls, and re-recording the replay is byte-identical

## Implementation Notes
- `fm-agent` cassette v2: `Exchange` gains optional `role`, `system_prompt`, `tools`, `usage`;
  `Cassette` gains `native_tools` and `context_window` (so a replay builds the same requests).
  `Cassette::find_call(used, &RequestKey)` returns the first unused exchange that sent exactly the
  request, in any order (concurrent read-only calls replay deterministically), else the reason.
- `fm-application` `agent/model_cassette.rs`: `RecordingGenerator` wraps any `ChatGenerator`,
  `ReplayGenerator` answers from a `Cassette`. `ChatGenerator::failure_detail` lets a replay report
  a mismatch even when the model-side error was swallowed by a tool's side call; `run_session`
  turns it into the run's failure.
- `HeadlessRequest.record`, `HeadlessModel::Replay(path)`, `HeadlessReport.recording_error`,
  `HeadlessError::Cassette`. A recording that is refused (secret) is reported, not written, and
  `fm-cli` then exits non-zero.
- Streaming deltas are replayed as one delta carrying the whole reply.

## Agent Notes
- Done and tested with scripted models: record plus replay of a session with a `summarize_file`
  side call (byte-identical re-recording), a changed-task mismatch with excerpt, a secret refused,
  v1 cassettes still read, the fm-cli flags.
- Not exercised by a dedicated test: sub-agent and compaction replay. They go through the same
  `ChatGenerator` seam as the side call, so they are covered by construction, not by a test of
  their own.
- A recorded cassette holds the files' contents that the model saw (tool results, prompts); only
  secret-looking text is refused, so do not share a cassette of a private folder.
- Live smoke run done once against a local Ollama (qwen3:14b, text protocol): recorded with
  --trajectory/--atif/--record, then replayed with --replay and no model; same answer and usage.
  The ATIF file was not run through Harbor's validator.
