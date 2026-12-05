# 0392 Agent runs shell commands itself in a sandbox

Status: done
Priority: high
Subsystem: backend, agent
Depends on: 0391

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. `run_command` (`crates/fm-agent/src/tools.rs` ~183) only interrupts with a
`CommandRequest` asking the person to run the line in their terminal; the agent cannot run tests,
builds or scripts and read the output itself.

## Acceptance Criteria
- `exec` tool: runs a command in the working folder with timeout, output byte cap, cancellation, exit code in the result
- Background processes: start, read new output, stop
- Every call goes through the 0391 policy (and 0364's command explanation when asking)
- Sandbox per platform documented (macOS seatbelt / Linux namespaces / Windows job objects, or explicitly none with policy-only); remote (SSH) working folders handled or refused clearly

## Implementation Notes
- Long-running work is a job, not a blocking call (spec rule).
- See `agent_host/sandbox.rs` for the existing sandbox.

## Agent Notes
- Created from the 2026-12-05 review; not started.
- 2026-12-05 done. Harness: `crates/fm-agent/src/exec.rs` — `CommandRunner` trait (host
  capability, `ToolContext.commands`), tools `exec {command, explanation, timeout_seconds?,
  background?}`, `process_output {id}`, `process_stop {id}`, `register_exec`. `exec` is
  `ToolClass::Execute`, does not ask by itself, subject = command line, so the 0391 policy decides:
  Plan refuses, Ask/AcceptEdits ask through `PermissionApprovals` (ToolCall card with the command
  and explanation), Auto runs; rules match `exec` + command globs (`git status*`). One line only
  (control chars refused), explanation required, timeout clamped 1..600 s (default 120).
- Host: `crates/fm-application/src/agent_host/exec.rs` — `ProcessRunner` (per turn) +
  `ProcessTable` (on `FileManagerService`, `agent_processes`). Runs `$SHELL -lc` (login shell for
  PATH; `/bin/sh` fallback) / `cmd /D /S /C` in the sandbox root, stdin null, env CI=1,
  GIT_TERMINAL_PROMPT=0, PAGER/GIT_PAGER=cat, NO_COLOR, TERM=dumb. stdout+stderr merged; first
  8 KiB + last 24 KiB kept with a "bytes left out" marker. Exit code in the result. Stops on
  timeout, on the request's cancellation token and on the host's `stopped` check (terminal);
  kills the whole process group (unix `process_group(0)` + `kill -KILL -- -pid`, Windows
  `taskkill /T /F`) — no `unsafe`/libc (workspace denies unsafe_code).
- Background: id `pN`, owned by the conversation id (chat) or terminal session id; max 4 per owner,
  16 total, 1 h lifetime; output read incrementally; killed on `process_stop`, conversation delete,
  terminal tab close, and service drop (`Drop for Running`).
- Sandbox: **none at OS level, policy-only**, documented in the module doc. Commands run as the
  person; the guard is the opt-in setting `agentPermissions.allowCommands` (default off; Settings →
  Assistant permissions switch, 8 locales) plus the 0391 policy. Without the switch the tools are
  not registered and the chat intro still says it cannot run commands. Remote (SSH/other provider)
  folders: `exec` refuses with a message pointing to `run_command`.
- "Long-running work is a job": foreground `exec` is bounded (≤600 s) inside the turn and
  cancellable; anything longer is a background process, not an operation-engine job (it does not
  touch files through the VFS).
- Tests: fm-agent `exec::tests` (validation, aliases, class/subject); host `agent_host::exec::tests`
  (exit code, timeout, stop, remote refusal, background owner isolation, caps, head/tail);
  terminal `exec_asks_first_and_runs_once_allowed`, `exec_is_not_offered_unless_turned_on_and_plan_mode_refuses_it`,
  `auto_mode_runs_exec_without_asking`. Windows commands in tests use `ping`/`dir /b` via cfg;
  not run on Windows locally.
- Follow-ups not done: OS sandboxes (seatbelt/landlock/job objects), a UI list of running
  background processes, 0364-style richer explanation on the card beyond the model's text.
