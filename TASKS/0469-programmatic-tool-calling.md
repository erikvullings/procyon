# 0469 Programmatic tool calling for read-only tools

Status: done (off by default: the A/B on one local model is inside the noise; no hosted model measured)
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

## Start here
- `crates/fm-agent/src/tool.rs` (tool trait), `crates/fm-agent/src/registry.rs` (dispatch and
  policy), `crates/fm-agent/src/turn.rs` (`run_calls`).
- 0411's A/B harness (read `TASKS/0411-*.md` for where variants are configured).

## Steps
1. Decision: use `rquickjs` (QuickJS) with no std modules. Add it as an optional dependency behind a
   `run-code` feature of `fm-agent`.
2. Create `crates/fm-agent/src/run_code.rs` with a `RunCode` tool: input `{ "code": string }`. Expose
   one global async function `tool(name, args)` that dispatches through the registry, allowing only
   tools whose `ToolEffect` is read-only. Each inner call goes through the same policy, footprint and
   redaction path as a direct call.
3. Limits: 10 s wall time (interrupt handler), 64 MiB memory, 50 inner calls, 64 KiB output. Return
   the script's final value as JSON text.
4. Record inner calls as child steps in the trajectory and turn report.
5. Add a pack flag `run_code` (off by default) and a 6-line prompt section with one example.
6. Run the 0411 A/B with and without the pack on one hosted and one local model; record results in
   `docs/evaluations/run-code-<date>.md`. Turn it on by default only for models where it wins.

## Verify
- Tests: a script calling `tool("read_file", …)` works; calling `write_file` is refused; an infinite
  loop stops at the time limit.
- `cargo nextest run -p fm-agent --features run-code`
- `pnpm run lint`

## Out of scope
- Write tools inside scripts. Network access from scripts.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: `run_code` is `crates/fm-agent/src/run_code.rs` behind the `run-code` feature
  (`rquickjs` 0.11, already in the workspace through `fm-plugin-runtime`, so no new crate;
  `fm-application` enables the feature). QuickJS has no file, network or process access; the
  script's only way out is `tool(name, args)`, which returns the call's text and throws on a
  refusal. Each call crosses a channel to the async side and is judged like a direct call: the tool
  must be `ReadOnly` (and not `run_code` itself), its paths go through the host's footprint check,
  the turn's `Policy` decides (new loop-owned slot `ToolContext.policy`; ask goes to the
  permission gate). Bounds: 10 s wall (interrupt handler plus the call timeout), 64 MiB, 50 inner
  calls, 64 KiB result. The pack (`RunCodePack`, `PackPolicy.run_code`) installs last so its
  registry snapshot holds every earlier read-only tool, MCP ones included. Tests: results, JSON
  results, catching a failed call, write tools refused, outside-folder and denied paths, call
  limit, endless loop, syntax error, big result, no `require`/`process`/`fetch`.
  On in a session with `PROCYON_RUN_CODE=1` (env var like `PROCYON_SEARXNG_URL`; no setting yet).
  Gaps: inner calls are not child events of the trajectory; the result of a run ends with a line
  naming them (`[run_code made N calls: ...]`), which the trajectory records as part of the
  result. The script is synchronous (no promises or `await`). The A/B on one hosted and one local
  model (step 6, `docs/evaluations/run-code-<date>.md`) is not run: it needs model endpoints and
  the 0474 runner's measured results. Keep it off by default until it has been.
- 2026-12-21 claude: the switch is a setting now: `agentPermissions.runCode` (settings page, all
  eight languages), read by the chat and terminal assistants; `PROCYON_RUN_CODE=1` still turns it
  on for headless runs. Off by default.
- 2026-12-21 claude: A/B run (qwen3:14b, 6 tasks x 2, off against on): 4/12 against 3/12, tokens and
  model calls equal, tool calls 3.7 against 2.8. Inside the noise, so `agentPermissions.runCode`
  stays off by default. Details and the local-against-hosted discussion are in
  `docs/evaluations/agent-bench-2026-12-21.md`. Not done: a hosted model and a larger task set.
- 2026-12-21 claude, review follow-up: results a script reads now pass the same `ResultFilter` as
  direct results (new loop-owned slot `ToolContext.result_filter`, ADR 0013), so a script cannot
  rebuild a secret from pieces; the log line names tools only (no arguments; made-up names show as
  `?`); a turn with no permission policy refuses the inner calls instead of judging them by a
  default; all results of one script together are bounded (8 MiB); the 64 MiB engine limit has a
  test. `approved: true` on inner calls stays: it is set only after the loop's own verdict (`Allow`,
  or `Ask` the person granted) and says exactly that. `PROCYON_RUN_CODE` overrides the setting in
  both directions (a bool setting cannot tell "off" from "unset"); documented in
  `docs/agent-harness/README.md`.
