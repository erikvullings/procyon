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

## Start here
- `crates/fm-agent/src/exec.rs` (`CommandRunner` trait).
- `crates/fm-application/src/agent/agent_host/exec.rs` (host runner) and
  `crates/fm-application/src/agent/agent_host/sandbox.rs` (path/command policy today).
- `crates/fm-agent/src/command_effects.rs` (classifier).
- Credential folders: `is_credential_folder` (search for it).

## Steps
One PR per platform: macOS, then Linux, then Windows.
1. Add `pub struct SandboxProfile { pub writable: Vec<PathBuf>, pub readable: Vec<PathBuf>,
   pub denied: Vec<PathBuf>, pub network: bool }` to `crates/fm-agent/src/exec.rs` and a field
   `sandbox: Option<SandboxProfile>` on the exec request.
2. macOS: generate a Seatbelt profile string (`(version 1) (deny default) (allow process-exec)
   (allow file-read* (subpath …)) (allow file-write* (subpath …)) (deny network*)` …) and run
   `/usr/bin/sandbox-exec -p <profile> <cmd>`. Put it in
   `crates/fm-application/src/agent/agent_host/os_sandbox/macos.rs`.
3. Linux: use Landlock (crate `landlock`) in a `pre_exec` hook when the kernel supports ABI ≥ 1;
   otherwise `bwrap` if installed (`--ro-bind / / --bind <ws> <ws> --unshare-net`); otherwise report
   "no sandbox available".
4. Windows: report "no sandbox available" in this task; AppContainer is a follow-up.
5. Profile defaults: writable = workspace + temp dir; readable = workspace, toolchain dirs, `/usr`,
   `/bin`, `/System` (macOS), `/etc`; denied = credential folders; network = false.
6. Add permission mode `sandboxed_auto`: commands that `command_effects` marks as not deleting, not
   escalating and not writing outside the workspace run sandboxed without asking.
7. Approval cards show "runs sandboxed" or "runs without sandbox". A sandbox denial returns a readable
   error to the model; the person can rerun unsandboxed after approving.

## Verify
- Platform tests behind `#[cfg(target_os = "...")]`: write outside the workspace fails; reading
  `~/.ssh/id_*` fails; `curl` fails with network off.
- `cargo nextest run -p fm-application sandbox`
- `pnpm run lint`; check macOS and Linux CI (add the `full-ci` label to the PR).

## Out of scope
- Windows AppContainer. Sandboxing the semantic worker or plugins.

## Model guidance
Recommended: **stronger model + human review**. Reason: OS sandbox profiles are security boundaries; a too-wide rule silently removes protection.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
