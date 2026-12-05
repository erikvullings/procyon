# 0391 Agent permission policy engine and modes

Status: done
Priority: high
Subsystem: backend, agent, frontend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. Permissions are ad-hoc booleans per host (`allow_web`, `allow_file_writes`,
`auto_approve` in `chat_agent.rs` `AgentRun`; `ConversationGrants`, `ApprovalBroker` in `agent_host`).
There is no rule language and no mode concept.

## Acceptance Criteria
- fm-agent has a `Policy`: ordered allow/deny/ask rules per tool and argument pattern (path globs, command prefixes, hosts), evaluated before every call using its `Footprint`
- Modes: read-only/plan, ask (default), accept-edits, auto — selectable per conversation
- Existing approvals (0364, 0371) and source gate (0370) expressed through the policy; denied calls return a clear result to the model
- Rules persisted in settings, editable in Settings UI, identical in http and tauri

## Implementation Notes
- Prerequisite for 0392, 0393, 0394, 0396.
- Never let a rule widen access beyond the sandboxed working folder.

## Agent Notes
- Created from the 2026-12-05 review.
- 2026-12-05 done. Harness: `crates/fm-agent/src/policy.rs` — `PermissionMode` (plan, ask,
  accept_edits, auto), `PermissionRule { tool, pattern?, permission }` with `*`/`?` globs,
  `Policy::decide(CallFacts) -> Verdict` (deny > ask > allow > mode default), `ToolClass` (Read,
  Edit, Execute, External), `PermissionGate` trait. `AgentTool` gained `class()`, `asks_person()`,
  `subjects()` (TypedTool: `class`, `asks_person`, `subject`; default subjects = footprint paths).
  Built-ins classified: edit/write = Edit+asks; run_command = Execute+asks, subject = command line;
  web_fetch subject = URL; summarize/propose_note*/output/unknown = Read; MCP sources = External+asks.
- Loop: `TurnOptions.policy: Option<Policy>` (`None` = pre-0391 behaviour). `run_permitted` decides
  per call: Deny → error result, tool not run; Allow → `ToolContext.approved = true` (FolderChanges
  and source tools skip their question); Ask → tools that ask themselves do, others go through
  `ctx.permission_gate`, refused without one.
- Mode defaults: Read always allowed; Plan denies Edit/Execute and untrusted/mutating External
  (trusted read-only External asks → runs); Ask asks for Edit/Execute/External; AcceptEdits allows
  Edit; Auto allows Edit and Execute but External still asks (code the person did not write).
- App: `agent_host/permissions.rs::request_policy(settings, requested_mode, auto_approve)` —
  explicit request mode wins, else settings default raised to AcceptEdits while the old
  auto-approve switch is on. `ChangeScope.auto_approve` removed: auto-approval now flows only
  through `ctx.approved`. `PermissionApprovals` (agent_host/source_gate.rs) shows other calls on
  the existing ToolCall approval card, "this session" remembered per tool.
- Settings: `fm-settings` `agent_permissions` (defaultMode + rules, sanitized, max 200 rules, 512
  chars) ↔ `AgentPermissionSettingsDto`; request DTOs (`ChatReplyRequestDto`,
  `TerminalAssistRequestDto`) gained `permissionMode`. OpenAPI + Orval regenerated.
- Frontend: Settings → Files & operations → Terminal: "Assistant permissions" editor
  (`features/settings/agent-permissions-editor.ts`, default mode + rule rows); chat header mode
  picker next to thinking effort (only while the chat reads a folder); terminal `/mode plan|ask|
  edits|auto|default`. i18n in all 8 locales. Verified in the mock runtime in the browser.
- Limits / follow-ups: `Allow` on `run_command` does not run it — the terminal still shows the
  command (auto-running stays the frontend's `/auto` + read-only logic) until 0392. Rules match
  footprint paths relative to the working folder; secret-looking paths (`.env`) are refused by the
  sandbox before the policy runs. Tauri host not exercised by hand (DTOs are shared, no host code
  changed).
