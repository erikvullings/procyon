# 0376 Split FileManagerService::from_config into per-area builders

Status: open
Priority: medium
Subsystem: backend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. `FileManagerService::from_config` (`crates/fm-application/src/service.rs`
~line 349) is a single 451-line function wiring providers, SSH, MCP, agent, semantic, knowledge,
operations etc. 0293 introduced `ServiceConfig` and deliberately left the body as-is.

## Acceptance Criteria
- `from_config` reads as a short sequence of area builders (e.g. `build_providers`, `build_agent`, `build_semantic`, `build_operations`) each returning a small struct of the services it creates
- No builder longer than ~80 lines; wiring order and shared `Arc`s (credential store, event bus, provider registry, SSH connection manager) explicit in the signatures
- No behaviour change; all tests green

## Implementation Notes
- Keep comments that explain why something is shared (e.g. `ssh_connections` shared between dialer and SFTP provider).
- Can be done before or after 0375; doing 0375 first removes some fields.

## Agent Notes
- Created from the 2026-12-05 review; not started.
