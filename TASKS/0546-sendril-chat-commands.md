# 0546 sendril chat: slash commands, custom commands and skills

Status: open
Priority: medium
Subsystem: agent, cli
Depends on: 0545

## Context
`chat` knows only `/help` and `/exit`. The harness already reads custom commands (`commands/*.md`, task 0400) and skills.

## Acceptance Criteria
- `/clear` starts a new saved chat; `/compact` shortens the history now; `/model [name]` shows or switches the model.
- `/<command> args` sends the expanded custom command of `.claude/commands` or `.agents/commands` (project and home).
- `/<skill> args` hands the model that skill's instructions and the arguments.
- `/help` lists all of them; Tab completes them; an unknown name is reported, not sent.

## Implementation Notes
`crates/fm-agent/src/{custom.rs,skills.rs}`, `packaging/sendril/src/{chat.rs,session.rs,model.rs}`.

## Agent Notes
- 2026-12-23 claude: created; part of `sendril` 0.3.0.
