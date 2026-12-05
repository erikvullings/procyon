# 0399 Headless agent mode in fm-cli

Status: done
Priority: low
Subsystem: backend, agent, cli
Depends on: 0381

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. `apps/fm-cli` has no agent. A non-interactive mode allows scripting,
CI use and running cassette evals (0366) outside the desktop app.

## Acceptance Criteria
- `fm-cli agent --folder <dir> --prompt <text>` runs one turn with a chosen LLM profile, streams steps, prints the answer
- JSON output option; non-zero exit on failure; policy from 0391 (default read-only)
- Uses the shared session from 0381, not a third copy of the loop

## Implementation Notes
- None yet.

## Agent Notes
- Done. `fm-cli agent --folder <dir> --prompt <text> [--profile <name|id>] [--allow-edits] [--allow-web] [--json] [--config-dir <dir>]` (`apps/fm-cli/src/agent.rs`). It calls the service's chat reply (`stream_chat_reply`), i.e. the shared `AgentSession` of 0381, in a scratch workspace/conversation that is deleted afterwards; no loop or tools are copied. Steps (including the token line from 0398) go to stderr as they happen, the answer to stdout; `--json` prints one object `{ok, answer, steps, changes, error}` instead. Exit 1 when the turn does not end with an answer (no model assigned, endpoint failure, consent needed, ...). Policy (0391): read-only (`Plan` mode, no writes) by default; `--allow-edits` uses `AcceptEdits` with file writes. Nobody can answer an approval prompt, so one (an edit outside what the mode allows, or `exit_plan_mode`) stops the turn and is reported as the error. `--profile` assigns that profile to the chat role like the settings screen does, so it persists. Uses the app's own settings directory (or `--config-dir`, handy for CI). Limits: `fm-cli` may not depend on `fm-server` (same architecture layer), so it builds the service with the in-memory credential store: profiles that need an API key from the OS keychain (cloud) do not work here; local endpoints do. Cassette evals are not wired in. Tested: request mapping, failure paths, JSON shape; not run against a live model.
