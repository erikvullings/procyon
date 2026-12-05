# 0387 Lua plugins contribute agent tools through ToolSource

Status: open
Priority: medium
Subsystem: backend, agent, plugins
Depends on: 0385

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0383. Only MCP implements `ToolSource` (`crates/fm-mcp/src/source.rs`); the
sandboxed Lua plugins (`fm-plugin-runtime`, `fm-plugin-api`, `PluginManager`) cannot extend the
agent. `SourceRegistry` already provides refresh generations, liveness, `SourceGate` approval and
the untrusted-results note.

## Acceptance Criteria
- A plugin can declare agent tools (name, description, JSON schema, read-only/exclusive) in its manifest/API
- `PluginManager` exposes them as a `ToolSource` installed into chat and terminal registries
- Calls run inside the existing resource limits, go through `SourceGate`, and plugin diagnostics/auto-disable apply
- Works identically in http and tauri hosts

## Implementation Notes
- ADR 0006: no arbitrary filesystem methods or native libraries in the plugin ABI — tools only get what the plugin API already grants.
- Read 0370 Agent Notes for the source registry contract.

## Agent Notes
- Created from the 2026-12-05 review; not started.
