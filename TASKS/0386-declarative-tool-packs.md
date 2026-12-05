# 0386 Declarative tool packs instead of registry string patching

Status: open
Priority: medium
Subsystem: backend, agent
Depends on: 0381

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0383. Hosts configure toolsets imperatively: `read_only_registry()` then
`registry.remove("web_fetch")`, `registry.describe("read_file", …)`, `register_file_changes(&mut r, allowed)`
→ `set_hidden(...)` (`crates/fm-application/src/chat_agent.rs` ~120, `terminal_assist/agent_tools.rs`).
Typos fail silently; enablement rules are scattered across hosts.

## Acceptance Criteria
- A `ToolPack` trait (e.g. `fn install(&self, registry: &mut ToolRegistry<I>, policy: &Policy)`) with packs for files, notes, skills, web, file changes, commands, sources
- Each pack declares when it is enabled; hosts list packs plus a policy instead of removing/hiding by name
- `read_only_registry` / `command_registry` become pack lists (or are removed)

## Implementation Notes
- Policy type should be the one introduced by 0391 if that lands first; otherwise a minimal struct that 0391 extends.

## Agent Notes
- Created from the 2026-12-05 review; not started.
