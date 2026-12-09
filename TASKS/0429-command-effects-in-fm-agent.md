# 0429 One command classifier, in fm-agent

Status: open
Priority: medium
Subsystem: backend, agent, frontend
Depends on: 0364, 0409

## Context
Procyon decides several things about shell lines that the assistant proposes. These decisions live
in different places with different parsers:
- `frontend/src/features/terminal/dangerous-command.ts` (≈610 lines): `parse`, `dangerOf`, the
  `REMOVERS`/`PRIVILEGE`/`DOWNLOADERS`/`SHELLS_WITH_C` tables.
- `frontend/src/features/terminal/command-effects.ts` (≈490 lines, 0364): `effectsOf`,
  `scanScript`, `isReadOnlyScriptCommand`. This produces the effects summary on approval cards and
  decides which read-only scripts run without asking (`terminal-drawer.ts`).
- `fm-agent` `policy.rs` (0409): `generalize_call` with its own denylist of shells, interpreters and
  destructive commands, and the `SHELL_SYNTAX` check on patterned allow rules.
- `fm-application` `agent/terminal_assist/command_details.rs`: its own word splitting to find
  script paths.

The 0409 audit left a gap: a rule is never proposed for a command that deletes or writes outside
the workspace, but only the frontend checks this, with `effectsOf`. `fm-cli`, headless runs and
any other client skip that check. Security decisions belong in the backend (the backend owns
authoritative state; both hosts behave the same). "Do not write a second parser" (0409) argues
for one parser in Rust, not for keeping the TypeScript one.

## Acceptance Criteria
- **One classifier in `fm-agent`** (layer 0, no workspace dependencies): a pure module, e.g.
  `command_effects.rs` (+ tests), ported from `dangerous-command.ts` and `command-effects.ts`.
  It covers parsing (quotes, separators, wrappers, `sh -c`, home expansion), danger kinds,
  command effects (programs, writes, deletes, network, privilege, outside-workspace targets) and
  the script scan (python and node, inline code and script files). The script scan stays a
  heuristic that only widens what asks: code it cannot read safely is "unknown", never
  "read-only". The caller supplies the site (workspace root, home) and script texts. The module
  does no I/O.
- **Behaviour is the same.** Every case in `dangerous-command.test.ts` and
  `command-effects.test.ts` becomes a Rust test-table row with the same expected result. Where
  the port deliberately differs, the row says why.
- **The backend uses it everywhere:**
  - `generalize_call` refuses a candidate when the classifier says the command deletes, writes
    outside the workspace, escalates privilege or cannot be read. This replaces the separate
    denylist.
  - The `SHELL_SYNTAX` allow-rule check uses the classifier's parse.
  - `command_details.rs` gets script paths from the classifier's parse.
  - The proposal is never offered, and an `alwaysAllow` is never accepted, for such a command.
    This holds in every host, including headless runs.
- **The effects reach the UI as data.** The approval and terminal-assist DTOs carry the effects
  summary, the danger kind and a `readOnly` verdict computed in the backend. Approval cards and
  the terminal drawer render them. Wherever the drawer decided a read-only script could run
  without asking, it now uses the backend's verdict.
- **The TypeScript classifier is removed:** `dangerous-command.ts`, `command-effects.ts` and their
  tests are deleted. `rule-proposal.ts` no longer vetoes; it shows what the backend offers. No
  frontend code parses shell lines any more. Exception: if the drawer must classify a line the
  person types themselves, without a backend call, document where and why; it then still uses the
  backend through a client method, not a local parser.
- Parity: HTTP, Tauri and mock adapters carry the new DTO fields, and the mock computes them
  through a fixture rather than a parser. Regenerate with `pnpm api:export && pnpm api:generate`.
- Tests: the ported tables; "a deleting or outside-writing command gets no proposal" in
  `fm-agent` and end to end in `fm-application` (terminal and headless); an `alwaysAllow` for such a
  command writes no rule; frontend rendering of backend-provided effects; tests use
  platform-neutral paths (no hardcoded Unix paths or `file:///` literals; derive from temp dirs or
  `#[cfg(windows)]` constants).
- `pnpm run lint`, `cargo nextest run -p fm-agent -p fm-application -p fm-transport-dto -p
  fm-server`, the full frontend vitest suite and `tsc --noEmit` pass; `pnpm api:check` clean.

## Implementation Notes
- Port faithfully first and refactor afterwards. The TypeScript tests are the specification.
- Windows: check how the TS code treats `cmd`/PowerShell lines and Windows paths, and keep that
  behaviour.
- Keep `fm-agent` free of `fm-*` dependencies (`crates/fm-test-support/src/architecture.rs`).
- Related: 0391 (policy), 0404 (tool capability rule), 0392 (`exec` through a `CommandRunner`).

## Agent Notes
- 2026-12-09 claude: drafted after the 0409 audit, which left the effects veto in the frontend only.
