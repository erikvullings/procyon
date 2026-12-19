# 0488 One command table for HTTP routes and Tauri commands

Status: open
Priority: medium
Subsystem: backend, desktop, transport
Depends on: none

## Context
Every capability is wired twice by hand: an axum route in `apps/fm-server/src/routes/` and a
`#[tauri::command]` in `apps/fm-desktop/src-tauri/src/commands.rs` (5.6k lines, ~347 commands), plus
the HTTP, Tauri and mock client adapters in the frontend (0419 addresses the client side). Parity is
kept by review and tests, and each new endpoint (every semantic task adds some) costs two backend
edits that mostly forward DTOs to `FileManagerService`.

## Acceptance Criteria
- A declarative command table (Rust macro or build-time codegen from the OpenAPI document) that, for
  each operation, names the DTOs and the service method. From it: the axum handler, the Tauri
  command and the Tauri `generate_handler!` list.
- Hand-written exceptions (streams, terminals, channels, file pickers) stay explicit and are listed
  in one place.
- A test fails when an OpenAPI operation has no Tauri command or the reverse.
- `commands.rs` shrinks to the exceptions; behaviour and generated client unchanged
  (`pnpm api:check` clean).

## Agent Notes
- 2026-12-19 claude: drafted from the general architecture review. Pairs with 0419.
