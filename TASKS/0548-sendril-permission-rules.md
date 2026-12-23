# 0548 sendril: allow, ask and deny rules in the config file

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: none

## Context
The harness has ordered permission rules (task 0391); `sendril` offers only the mode switches.

## Acceptance Criteria
- `[[permissions]]` tables (`tool`, `pattern`, `permission`) at the top and in profiles; both apply.
- `deny` wins over `ask` over `allow`, also under `--auto-approve`.
- Rules offer no tool by themselves and `allow` does not apply in read-only or plan mode.
- `config refresh` keeps them.

## Implementation Notes
`packaging/sendril/src/{config.rs,session.rs,approval.rs}`, `sendril_agent::policy`.

## Agent Notes
- 2026-12-23 claude: created; part of `sendril` 0.3.0.
- 2026-12-23 claude: done (`config::Rule`, `policy_for`, `LocalCommands::with_rules`). `allow` rules
  stay off after a plan is approved too.
