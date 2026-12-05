# 0399 Headless agent mode in fm-cli

Status: open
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
- Created from the 2026-12-05 review; not started.
