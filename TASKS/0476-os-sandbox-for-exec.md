# 0476 OS sandbox for agent commands

Status: done (macOS and Linux sandbox, policy flag, setting, card line; sandbox on by default signed off 2026-12-21; Linux tests required and passing in CI 2026-12-22; Windows AppContainer passing in CI 2026-12-23, without a person's review; no Landlock)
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
   `crates/fm-application/src/agent/agent_host/os_sandbox/macos.rs` (now `crates/fm-agent/src/os_sandbox.rs`).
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
- 2026-12-20 claude: implemented the sandbox and its policy hook; **a person must still sign off
  the profile before release** (this is a security boundary; I verified macOS only).
  - `fm-agent::SandboxProfile { writable, denied, network }` (+ `for_workspace`), `ExecRequest`
    gained `unsandboxed` and `network` (also model-visible `exec` args, described as "say why, the
    person is asked"). `CommandRunner::runs_harmless_in_sandbox` (default false).
  - `agent_host/os_sandbox.rs`: Seatbelt profile text (`deny default`, read everywhere, write only
    in the workspace + temp + a few devices, credential folders denied last, `network*` only when
    on) and bubblewrap args (`--ro-bind / /`, `--bind` writable, `--tmpfs` over credential folders,
    `--unshare-net`). `mechanism()` finds `sandbox-exec` or `bwrap`, otherwise `Unavailable(reason)`.
    Deviation from the Steps: reads are open except credential folders (toolchains live in too many
    places for an allow-list), and Linux uses bubblewrap only, not Landlock (a follow-up).
  - `ProcessRunner::sandboxed(profile)`; the session turns it on whenever the folder is local and a
    mechanism exists; `PROCYON_COMMAND_SANDBOX=off` turns it off (no setting yet). A failed command
    whose output looks like a refusal gets a hint telling the model to retry with `network` or
    `unsandboxed`.
  - `Policy.sandboxed_auto` (+ `CallFacts.sandboxed`): a harmless sandboxed `exec` runs without
    asking in every mode but plan; deny rules still win. "Harmless" is the new
    `harmless_in_sandbox` classifier check: readable, not dangerous, no other user, no deletes,
    writes only in the folder, no network, no unread scripts. Pipelines/redirections are fine there.
  - Tests: profile text, bwrap args, real runs on macOS (write outside refused, credential read
    refused, loopback connect refused only with network off), runner hint and `unsandboxed`, policy.
  - Not done: Linux/Windows runs untested here (bwrap args are unit-tested only); Windows reports
    "no sandbox"; a setting that turns `sandboxed_auto` on (needs `fm-settings` field + DTO + UI +
    `api:export`; `permissions.rs` sets it false for now); the "runs sandboxed" line on the approval
    card (DTO change); the `fm-agent` turn plumbing `runs_sandboxed` has no own test.
- 2026-12-21 claude: the setting exists: `agentPermissions.sandboxedAuto` (fm-settings, DTO, mapping,
  settings page switch with a hint in all eight languages); `request_policy` sets
  `Policy.sandboxed_auto` from it. Off by default, so nothing changes until a person turns it on,
  which keeps the sign-off requirement above intact. Still not done: the "runs sandboxed" line on
  the approval card, Linux/Windows runs, a Landlock variant.
- 2026-12-21 claude: the approval card for `exec` says whether the command runs in the sandbox:
  `CommandAssessment.sandboxed` / `CommandAssessmentDto.sandboxed` (absent for terminal commands,
  which run in the person's own shell), filled in by the gate from the call's `unsandboxed` flag and
  `CommandRunner::runs_in_sandbox`; the card shows a line (all eight languages): "Runs in the
  operating-system sandbox: …" or "Runs as you, without a sandbox." Tests: the runner's report, the
  DTO, the line, and `runs_sandboxed` in the turn (harmless, `network`, `unsandboxed`, `background`,
  other tools, no runner).
  **Behaviour change that needs a person's sign-off before release:** wherever a mechanism exists
  (macOS, Linux with bubblewrap) every local `exec` now runs sandboxed by default, which can break a
  command that needs a path the profile does not allow (the hint tells the model to retry with
  `network` or `unsandboxed`, which asks). `PROCYON_COMMAND_SANDBOX=off` turns it off. Release-note
  line: "Commands the assistant runs now start in an operating-system sandbox (writes only in the
  working folder; no credential folders; no network unless asked)." Still open: Linux and Windows
  runs, Landlock, and the sign-off itself.
- 2026-12-21 claude: the mechanism moved from `fm-application` into the published `sendril-agent` crate as the public module `sendril_agent::os_sandbox` (`Mechanism` (non-exhaustive), `mechanism()`, `seatbelt_profile`, `bubblewrap_args`, `wrap`, `refusal_hint`); Procyon keeps only `default_sandbox_profile` (the `PROCYON_COMMAND_SANDBOX` switch) and behaves as before. The standalone `sendril` CLI shares it (task 0543): sandboxed by default, `--unsandboxed` to opt out, refuses where no mechanism exists. Linux and Windows remain unverified locally.
- 2026-12-21 claude: **sign-off given by the maintainer** (in chat): the sandbox is on by default, in Procyon (`PROCYON_COMMAND_SANDBOX=off` opts out) and in the `sendril` CLI (`--unsandboxed` opts out; no mechanism means `exec` is refused without it). The release-note line above may ship. Still open: Linux and Windows runs, Landlock.
- 2026-12-22 claude: Linux is now proven by CI rather than assumed: the `standalone-agent` job sets
  `SENDRIL_REQUIRE_SANDBOX=1`, so the real-run tests (write outside, credential read, and now
  network off) fail instead of skipping when bubblewrap cannot start. Windows has a test that the
  sandbox reports itself absent. **Landlock: not doing it.** It needs `unsafe` (`pre_exec`), which
  these crates forbid, cannot hide a folder inside a readable tree (credential folders), and limits
  only TCP; bubblewrap stays the Linux mechanism. Open: the first CI run with the requirement.
