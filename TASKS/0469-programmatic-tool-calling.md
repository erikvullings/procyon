# 0469 Programmatic tool calling for read-only tools

Status: open
Priority: low
Subsystem: backend, agent
Depends on: 0411, 0476

## Context
Every tool result goes into the context in full (bounded at 64 KiB). Questions like "which of these
200 files import X and how big are they" cost many calls and large results. MiniMax Code's default
`run_code` lets the model write a short sandboxed JavaScript program (QuickJS in WebAssembly) that
calls `read`, `grep`, `glob` and `web_fetch`, filters locally and returns a compact result; its
technical report attributes much of a ~57 % token reduction to it. Small local models may do worse
with it, so it must earn its place on 0411's A/B.

## Acceptance Criteria
- A `run_code` tool behind a pack flag, off by default. The script runs in an embedded,
  deterministic interpreter (e.g. `rquickjs` or a WASM runtime) with no file, network or process
  access of its own: it can only call the registry's **read-only** tools through the same policy,
  footprint and redaction path as direct calls.
- Bounds: wall time, memory, number of inner calls, output bytes. Inner calls appear in the
  trajectory and the turn report as children of the `run_code` call.
- The prompt section documents the API in a few lines with one example.
- 0411 A/B on the standard task set with at least one hosted and one local model: tokens, steps,
  success. The pack becomes default only for models where it wins.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
