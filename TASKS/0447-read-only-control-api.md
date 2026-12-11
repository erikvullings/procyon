# 0447 Read-only control API for launchers and scripts

Status: open
Priority: low
Subsystem: desktop
Depends on: 0442

## Context
Arke exposes one JSON format over a window message and `arke.exe --api`: report state
(windows, tabs, panes, selection), open a path, run a palette command by id, list command ids,
and search the name index. Commands that change files are refused by design. It is what
launchers (Raycast, Alfred, Listary, AutoHotkey) need.

## Acceptance Criteria
- `fm-cli` (or `procyon` on the PATH) talks to the running desktop instance over a local,
  owner-only channel (Unix socket / named pipe) with these commands: `state`, `open <path>
  [--new-tab] [--select <name>…]`, `run <command-id>`, `commands`, `search <query> [--limit]
  [--scope]`.
- Any command that would change files is rejected with a typed error, whatever its command id.
- The channel authenticates the caller as the same user; nothing listens on the network.
- Documented in `docs/integration.md` with examples for Raycast and AutoHotkey.

## Agent Notes
- `fm-mcp` covers agent tools; this is a separate, deliberately smaller surface.
