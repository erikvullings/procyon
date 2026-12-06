# 0376 Split FileManagerService::from_config into per-area builders

Status: done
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
- Created from the 2026-12-05 review.
- Done: `service/build.rs` holds the builders (`build_providers`, `build_connections`, `build_remote_terminals`, `build_llm_profiles`,
  `build_persisted_stores`, `load_settings`, `build_operations`, `build_semantic`, `build_scans`, `build_plugins_and_actions`,
  `build_semantic_components`), each taking its shared handles (credential store, event bus, provider registry, SSH manager, settings)
  as parameters and returning a small struct. Longest builder is 55 lines. The sharing comments (SSH manager, OneDrive token
  resolver, second `SshResolver`) moved with the code. `OneDriveAuthorizationServiceConfig` gained `Clone`.
- `from_config` went from 451 to 159 lines: about 45 are builder calls, the rest is the flat `Self { .. }` field literal, which
  stays because `FileManagerService` keeps its flat fields.
- Settings now load before the providers are built (they only depend on the settings store), so the settings warning notification
  precedes any provider-side events; nothing else changed order.
- Verified: clippy `-D warnings` clean; fm-application, fm-server, fm-cli tests pass. `semantic_indexing` OCR tests fail intermittently
  under a loaded full run and pass in isolation (they also failed once before this change).
