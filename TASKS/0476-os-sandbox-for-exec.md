# 0476 OS sandbox for agent commands

Status: open
Priority: medium
Subsystem: backend, agent, desktop
Depends on: none

## Context
`exec` (0392) runs through the host `CommandRunner` with no OS sandbox; safety rests on the
permission policy and the command classifier (0429), which is a heuristic by design ("code it
cannot read safely is unknown"). Once a person allows a rule, the command runs with the person's
full rights. MiniMax Code ships an OS sandbox (Seatbelt on macOS, bubblewrap/Landlock on Linux);
Codex and Claude Code do the same. With a sandbox, more commands can run without asking.

## Acceptance Criteria
- A `SandboxProfile` for `CommandRunner`: write access only to the working folder and a temp
  folder; read access to the working folder, toolchains and system paths; no access to credential
  folders (`is_credential_folder`); network off unless the call or the rule allows it.
- macOS: `sandbox-exec` profile (Seatbelt). Linux: Landlock where available, bubblewrap otherwise.
  Windows: a restricted token / AppContainer, or "no sandbox" reported honestly.
- A new permission mode (or rule flag) "run sandboxed without asking" for commands the classifier
  marks as not deleting, not escalating and not writing outside the workspace.
- The approval card says whether a command runs sandboxed. A sandbox denial comes back to the model
  as a readable error, and the person can rerun unsandboxed after approval.
- Tests per platform behind `cfg`: writing outside the folder fails; reading `~/.ssh` fails;
  network is refused when off.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
