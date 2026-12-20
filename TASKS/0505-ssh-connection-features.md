# 0505 SSH: keyboard-interactive, jump hosts, ~/.ssh/config, certificates

Status: open
Priority: medium
Subsystem: backend, remote, frontend
Depends on: none

## Context
`fm-ssh` authenticates with password, private key and the SSH agent. Missing, and common in
companies, universities and HPC centres:
- **keyboard-interactive** (two-factor prompts, OTP, Duo). Servers that require it cannot be reached.
- **Jump hosts** (`ProxyJump`/bastion): many internal servers are only reachable through one.
- **`~/.ssh/config`**: people already have their hosts, users, ports, keys and jumps there; each has
  to be retyped as a Procyon connection.
- **OpenSSH user certificates** (`-cert.pub`), used by many organisations instead of
  `authorized_keys`.

## Acceptance Criteria
- keyboard-interactive: server prompts shown in a dialog (echo on/off as the server says), several
  rounds, cancel; never stored unless the prompt is the password and the person opts in.
- Jump hosts: a connection can name another saved SSH connection (or a chain) as its jump; the
  inner session runs over a `direct-tcpip` channel of the outer one. Host keys are verified for
  every hop.
- Import from `~/.ssh/config` (and `Include`d files): `Host` aliases with `HostName`, `User`,
  `Port`, `IdentityFile`, `ProxyJump`, `IdentitiesOnly`, `CertificateFile`; wildcards applied;
  preview before import; re-import updates rather than duplicates.
- Certificates: a key with a matching `-cert.pub` authenticates with the certificate.
- Host-key mismatch messages name the hop.
- Tests with the `fm-ssh` fixture: keyboard-interactive with two prompts; a two-hop jump; config
  parsing fixtures.

## Start here
- `crates/fm-ssh/src/session.rs` (`authenticate`), `crates/fm-ssh/src/known_hosts.rs`,
  `crates/fm-ssh/src/fixture.rs` (test server).
- Connection model: `crates/fm-connections/src/configuration.rs` (SSH configuration).
- Editor: `frontend/src/features/connections/connection-editor.ts`.

## Steps
One PR each: keyboard-interactive, jump hosts, config import, certificates.
1. keyboard-interactive: call russh's keyboard-interactive auth; for each server prompt round, emit a
   connection event with the prompts (text, echo flag); the frontend shows a dialog; answers return
   through a one-shot channel; cancel aborts. Add support to the fixture server for a two-prompt
   challenge and test it.
2. Jump hosts: add `jump: Option<ConnectionId>` (a chain is followed recursively, max depth 4) to the
   SSH configuration. Connect the jump connection, open `direct-tcpip` to the target host:port, run
   the target SSH session over that channel. Verify host keys for every hop with the same
   known-hosts store. Test with two fixture servers.
3. Import `~/.ssh/config`: parse `Host`, `HostName`, `User`, `Port`, `IdentityFile`, `ProxyJump`,
   `IdentitiesOnly`, `CertificateFile`, `Include` (glob); apply `Host *` defaults; skip wildcard-only
   hosts. Dialog lists hosts with checkboxes; re-import matches by alias and updates.
4. Certificates: when `<key>-cert.pub` exists (or `CertificateFile` is set), authenticate with the
   certificate (russh supports OpenSSH certificates in recent versions; check the pinned version and
   record the result).

## Verify
- `cargo nextest run -p fm-ssh`, `-p fm-connections`; `pnpm --dir frontend exec vitest run
  src/features/connections`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the SSH review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
