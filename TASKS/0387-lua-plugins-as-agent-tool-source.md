# 0387 Lua plugins contribute agent tools through ToolSource

Status: done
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
- Done. Manifest `contributions.agent_tools = true` (Lua only, needs an entrypoint). The entrypoint returns `agent_tools()` (array of `{name, description, schema, read_only}`) and `call_tool(name, args)` (returns a string). `PluginRuntime::agent_tools`/`call_agent_tool` run in the usual budgeted VM with no host services and count failures toward auto-disable. `plugin_agent_tools.rs` turns each enabled plugin into one `ToolSource` (`plugin_<id>`) in the shared registry; `PluginManager::sync_agent_tools` runs from `ensure_mcp_started` before every chat and terminal request and retires sources of disabled or auto-disabled plugins. Trusted source: read-only tools skip approval, all others ask through `SourceGate`. Same code path in http and tauri hosts. Not verified with a live model.
