# 0551 sendril: agents from `agents/*.md` (moved from Procyon)

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: none

## Context
`discover_custom` already reads `agents/<name>.md` (description, `tools`, body) next to commands.
Only Procyon uses them: `custom_invoked` (`crates/fm-application/src/agent/agent_host/mod.rs`) adds
the body to the question and limits the turn to the listed tools (`only_tools`,
`limit_tools`). sendril ignores them.

## Acceptance Criteria
- The persona wording and tool limit live in `sendril-agent`, used by Procyon and sendril; Procyon
  behaves as before.
- `sendril chat`: `/<agent> question` runs that turn as the agent; listed in `/help` and Tab
  completion. `sendril run --agent NAME` does the same for one run.
- `tools` only narrows what the run already allows: it never adds edit or exec, and permission
  rules still apply.
- Project agent files get the same link and secret checks as commands; a name used by both a
  command and an agent is resolved predictably and documented.

## Implementation Notes
- `crates/fm-agent/src/custom.rs`; `packaging/sendril/src/chat.rs` (`Catalogue`), `session.rs`.
- To check: Claude Code tool names in `tools` (`Read`, `Bash`) against ours; a limit that matches
  no tool must not silently leave the agent with none or with all.

## Agent Notes
- 2026-12-23 claude: done (`agent_prompt`, `canonical_tool`; sendril `agent_limit` adds deny rules
  for the turn; `--agent`). Procyon now understands Claude Code tool names too (`Read` matched no
  tool before). Sub-agents are denied under a tool limit, which would not reach them.
- 2026-12-23 claude: review by a second agent: a block or empty `tools` list gave every tool. Fixed,
  in Procyon too (`CustomEntry::tools` is an `Option`).
