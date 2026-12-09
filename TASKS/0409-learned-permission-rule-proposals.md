# 0409 Propose permission rules from repeated approvals

Status: done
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
- 2026-12-09 claude (audit): audited every criterion against the code; fixed two gaps.
  - Audit (criterion -> result): generalisation fn `policy.rs` `generalize_call` + table tests in
    `policy/tests.rs` (exec, file, MCP, forbidden) -> met; deny/ask conflict drop
    (`conflicts_with_rules`, `Learning::candidate`) -> met; effects veto -> met with documented
    deviation (below); counts persisted, reset on a covered denial, threshold setting default 3
    (`DEFAULT_RULE_SUGGESTION_THRESHOLD`), proposal on the next approval at the threshold
    (`learned_rules.rs` + tests) -> met; third choice in chat and terminal (`proposalButtons` in
    `file-approval-card.ts` and `terminal-drawer.ts`) -> met; "don't suggest again" -> FIXED (was
    approve-and-suppress); terminal `/permissions` lists all rules, marks learned, removes learned
    -> met; accept writes a `learned` allow rule via the settings store (`Settings` is what
    `settings_mapping.rs` serialises; mapping carries `learned` and the threshold) and applies from
    the next call of the same request (`Learning::accepted_covers`) -> met, now with a service test;
    tests: HTTP/Tauri adapter parity for the approval answer -> was MISSING, added; lint/tests/
    `api:export`+`api:generate` -> clean.
  - Effects veto decision: 0364's classifier (`effectsOf`, `command-effects.ts`) exists only in
    TypeScript; the backend `command_details.rs` only reads script files for the description and
    does no classification. Per 0364 ("no second parser") it is not ported. The veto is applied in
    `offeredProposal`, the one function both the chat card and the terminal card use, so no surface
    shows a vetoed exec proposal. The backend keeps its conservative denylist (`BROAD_COMMANDS`,
    shell syntax) at offer time and now also refuses to accept: `Learning::approved` writes a rule
    only when it equals the one the backend itself would offer for that call right now (a forged,
    stale, suppressed or denylisted proposal adds no rule). The wire answer never carries a rule.
  - Fixed "don't suggest again" (old limit 4): it is an action, not an approval. Backend
    `ApprovalBroker::decide` passes `dontSuggest` to the waiting call without closing the question
    (mpsc instead of oneshot; `Waiter::answer` takes a callback), `Approver::ask` stores the
    suppression and keeps waiting for approve/decline; `Learning::suppress` replaces
    `Accept::DontSuggest`. Chat (`chat-wiring.ts approve`) and terminal (`answerFile`) keep the
    card open without the offer. Label now "Don't suggest this rule again" in all 8 locales.
    Status header was `open` while the notes said in_progress; now `done`.
  - New tests: `cargo nextest run -p fm-application approvals:: learned_rules the_fourth dont_suggest
    an_accepted` (broker keeps question open; forged/suppressed accept adds no rule; terminal e2e:
    offer on 4th call, suppression keeps it off the 5th, no rule written; service sink writes a
    learned allow rule, threshold default 3); `pnpm --dir frontend exec vitest run
    src/app/chat-wiring.test.ts src/features/terminal/terminal-drawer.test.ts
    src/api/client/file-approval-parity.test.ts`.
  - Remaining limits: (1) effects veto is frontend-only by design (above); a backend-only client
    (headless, other UIs) relies on the denylist and the person reading the rule. (2) file proposals
    cover `edit_file`/`multi_edit`/`write_file`; interrupt-style tools are not covered. (3) the
    Rust parity coverage is the shared serde form test in `fm-transport-dto/src/file_approval.rs`;
    both handlers take the same DTO and call the same service method.
