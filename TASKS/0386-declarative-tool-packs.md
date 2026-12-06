# 0386 Declarative tool packs instead of registry string patching

Status: done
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
- Done. `fm-agent/src/packs.rs`: `ToolPack<I>::install(registry, &PackPolicy) -> Installed`; packs: `FilesPack` (optional `read_file` description), `NotesPack`, `SkillsPack`, `WebPack`, `FileChangesPack`, `ExecPack`, `RunCommandPack`, `SourcesPack`. `ToolRegistry::from_packs` builds the registry. `AgentSession::open` takes the host's extra packs and builds the standard list itself from `SessionSetup`, so no host removes, hides or re-describes tools by name any more. `read_only_registry`/`command_registry` stay as thin pack lists for tests and evals. `PackPolicy` is deliberately only enablement switches; the permission `Policy` (0391) stays separate.
