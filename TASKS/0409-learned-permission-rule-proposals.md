# 0409 Propose permission rules from repeated approvals

Status: open
Priority: medium
Subsystem: backend, agent, frontend, settings
Depends on: none

## Context
Idea 2 of the self-improvement set (0408–0411). The person often approves the same `ask` verdict
repeatedly, such as `exec git status`, `edit_file` under `src/`, or one MCP tool. Each approval
costs a round trip and teaches the harness nothing. After N approvals of the same generalised
call with no denial in between, the approval prompt should offer a rule: "Always allow `git
status*`?" Accepting writes a normal `allow` rule into the person's permission settings (0391).
The harness never adds or widens a rule by itself.

## Acceptance Criteria
- A pure function in `fm-agent` (`policy` module) generalises an approved call to a candidate
  `PermissionRule`:
  - `exec`: the command's leading words up to the first argument that looks like a path or flag
    value (`git status*`, `cargo test*`). Never a bare interpreter or shell (`bash*`, `python*`,
    `sh*`, `node*`), never `*`.
  - File tools: the parent directory glob of the subject (`src/features/*`), never the workspace
    root or above.
  - Other tools (MCP, plugin): the tool name with no pattern.
- The candidate is dropped when it would cover a subject that an existing `deny` or `ask` rule
  matches, or when 0364's effects summary classifies the approved command as deleting or writing
  outside the workspace.
- `fm-application` counts approvals per candidate (persisted, small JSON under app data). A
  denial of a call that the candidate covers resets the count. Once the count reaches a threshold
  (setting, default 3), the next approval event for a call the candidate covers carries the
  proposal.
- The approval UI shows the proposal in both chat and terminal as a third choice beside
  approve/deny ("Approve and always allow `git status*`"), plus a "don't suggest again" action
  that stores a suppression. The terminal `/permissions` (or equivalent) lists rules the person
  accepted this way, marked as learned, so they can be removed.
- Accepting writes through the existing settings path (`settings_mapping.rs`) and applies from the
  next call in the same turn onward.
- Tests: generalisation table (exec, file, MCP, forbidden shapes); conflict with deny/ask rules
  drops the candidate; count reset on denial; proposal appears at the threshold; parity tests for
  the HTTP and Tauri adapters of the approval DTO.
- `pnpm run lint`, the relevant Rust tests and frontend tests pass; `pnpm api:check` clean.

## Implementation Notes
- `crates/fm-agent/src/policy.rs` (`PermissionRule`, `glob_matches`, `CallFacts` subjects),
  `crates/fm-application/src/agent/agent_host/{approvals,approver,permissions}.rs`,
  `fm_settings::AgentPermissionSettings`.
- Command effects: 0364 (`explained command approvals`); reuse its classification and do not
  write a second parser.
- Security: this is a convenience, not a security control. The person still sees and accepts every
  rule, and a learned rule is an ordinary rule they can delete. Do not lower the mode itself.

## Agent Notes
- 2026-12-07 claude: drafted from the self-improvement discussion (see 0408 Agent Notes).
- 2026-12-07 claude: implemented, Status left `in_progress` for review.
  - `fm-agent`: `policy.rs` adds `generalize_call` (exec: leading command + subcommand before the first flag/path, never shells/interpreters/wrappers/destructive commands or chained/redirected lines; file tools: parent folder glob, never root/outside; other tools: name only), `conflicts_with_rules` (literal-prefix overlap with deny/ask rules, errs towards conflict) and `rule_key`. `FileApproval.proposal: Option<RuleProposal>`.
  - `fm-application`: `agent/learned_rules.rs` (counts + suppressions in `agent-learned-rules.json`, fs2-locked, content-free), `Learning` held by the `Approver` per request; `Approver::ask` takes a `Call` (tool + subjects), attaches the proposal at the threshold, resets counts on a denial of a covered call, and applies an accepted rule to later calls of the same request (rule overlay, because `TurnOptions.policy` is immutable). `service/agent_learned_rules.rs` writes the accepted rule as a `learned: true` allow rule through the settings store. New decisions `alwaysAllow` and `dontSuggest` (approve once plus accept/suppress). Settings: `ruleSuggestionThreshold` (default 3, 0 = never), `learned` on rules.
  - Frontend: `features/file-approval/rule-proposal.ts` (buttons on the shared card, used by chat and terminal), effects veto via 0364 `effectsOf` (deletes, writes outside the workspace, unreadable lines), `/permissions` and `/permissions remove <n>` in the terminal, learned marker and threshold in the settings editor, i18n in all 8 languages, settings mapping keeps `learned`/threshold.
  - Limits: (1) the glob rule `git status*` also matches chained text such as `git status; rm x`; the generalisation refuses chained lines, but a later model call with a chain still matches the learned rule. (2) The effects veto is frontend-only; the backend uses a conservative command denylist. (3) File proposals cover `edit_file`/`multi_edit` as `edit_file` and `write_file`; chat note proposals and similar interrupt-style tools are not covered. (4) "Don't suggest again" also approves this one call.
- 2026-12-07 claude: limit (1) fixed for all allow rules, not only learned ones (it was a pre-existing
  hole in `Policy::decide`): a patterned `allow` rule now covers a call only when it matches *every*
  subject, and never an `Execute` subject containing shell syntax (`SHELL_SYNTAX`). `deny`/`ask` keep
  any-subject matching. Test: `a_patterned_allow_rule_never_covers_a_chained_command_or_a_partial_call`.
