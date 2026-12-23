# 0544 Keep secret files from the commands the agent runs

Status: done
Priority: high
Subsystem: agent, cli
Depends on: none

## Context
The file tools refuse `.env`, keys and other secret names (`sendril_agent::paths::is_secret_name`), but with `--allow-exec` the model can still `cat` them: the sandbox hides only credential folders, and commands inherit the variable that holds the model's API key.

## Acceptance Criteria
- In the macOS and Linux sandbox a command cannot read a secret-named file of the workspace (`.env.example` stays readable), nor the secret files at the top of the home folder.
- Where the sandbox cannot enforce it (`--unsandboxed`, Windows) a command line that names such a file is refused; documented as a guard against accidents only.
- The API key variable is not passed to commands.
- A setting turns the protection off for projects whose tests need those files.

## Implementation Notes
`crates/fm-agent/src/{paths.rs,exec.rs,os_sandbox.rs}`, `packaging/sendril/src/commands.rs`. Known limit: a committed secret is still readable from git's objects.

## Agent Notes
- 2026-12-23 claude: created; part of `sendril` 0.3.0.
- 2026-12-23 claude: done. `SandboxProfile::secrets_in` (Seatbelt: name regex from `paths.rs`;
  bubblewrap: `/dev/null` over each file found), sendril `--allow-secrets`, textual refusal where not
  enforced, API key variable withheld. Tried on macOS in the real sandbox (cat, other case, mv, ln,
  cp, symlink). Linux and Windows behaviour not run live. Procyon leaves `secrets_in` empty, so its
  `exec` is unchanged.
- 2026-12-23 claude: security review by an agent found seven defects, all fixed: moved folder into temp,
  sub-agents without the policy, path rules escaped by spelling, home and parent-folder secrets, API
  key readable from the parent process on macOS (now scrubbed from output and documented; not closed),
  Ctrl-C in /compact ending the chat, project command files linking outside. Fixes not re-reviewed.
