# 0505 SSH: keyboard-interactive, jump hosts, ~/.ssh/config, certificates

Status: done (agent certificates not done, see notes)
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
- 2026-12-20 claude: **backend in `fm-ssh` done, wiring open.** Status stays in-progress.
  - `ssh_config.rs`: `parse_ssh_config` (Host/HostName/User/Port/IdentityFile/CertificateFile/
    ProxyJump/IdentitiesOnly, `Include` through a caller-supplied loader with depth limit, `Host *`
    defaults, first value wins, `!negation`, `Match` skipped, wildcard-only hosts not listed) and
    `proxy_jump_hops`. 7 tests.
  - `SshCredential::KeyboardInteractive(Arc<dyn KeyboardInteractiveResponder>)`: several rounds,
    echo flag, cancel gives `SshError::Cancelled`, 8-round cap. Fixture asks password then a code.
  - `SshConnectionParameters.jump: Option<Box<SshJump>>` (own known-hosts key per hop, max 4):
    the session runs over `direct-tcpip` of the outer one. Fixture acts as a jump host. Tests: one
    hop, two hops, each hop verifies its own host key, chain limit.
  - `SshCredential::PrivateKeyWithCertificate`: `authenticate_openssh_cert`. Fixture accepts a
    certificate for the authorized key without checking the CA, so the test proves the client sends
    a valid certificate, not that CA trust works. The pinned russh (0.65) supports it.
  - Connect errors now carry the underlying russh error text.
  - **Not done:** nothing outside `fm-ssh` uses these yet. Still open: `jump` and certificate/
    keyboard-interactive in the `fm-connections` configuration and the application resolver
    (`fm-application/src/remote/ssh.rs`), prompt events and the dialog (frontend, both runtimes),
    the `~/.ssh/config` import dialog and its re-import-by-alias, naming the hop in host-key
    errors, the agent's certificates.
- 2026-12-20 claude: **jump hosts and certificates wired end to end; keyboard-interactive and the
  config import are not.**
  - `SshConnectionConfiguration` (and its DTO, OpenAPI, generated client) gained `jump` (another
    saved connection id) and `certificate_file`. `SshResolver` builds the whole chain (loop and
    depth-4 checks, each hop under its own known-hosts key); `SshDialer` uses it, so connect/test
    go through the jump host too. `<key>-cert.pub` beside a key file is picked up automatically.
    Test: a saved connection behind a saved jump host connects through it; a connection naming
    itself does not.
  - Editor: jump-host select (other SSH connections) and certificate-file field, 8 locales.
  - **Still open:** keyboard-interactive has no entry point outside `fm-ssh` (needs a method in
    the configuration, a prompt event, an answer/cancel endpoint and Tauri command, the dialog and
    the three runtime adapters); the `~/.ssh/config` import (preview dialog, reading the file on
    the backend host, update-by-alias on re-import); naming the hop in host-key messages; host
    probe of a connection that needs a jump host (the probe still dials directly).
- 2026-12-22 claude: **keyboard-interactive, jump-aware host probe and the `~/.ssh/config`
  import done.**
  - Keyboard-interactive: method `keyboardInteractive` in the configuration, DTO, editor and 8
    locales. `SshPromptBroker` (`fm-application/src/remote/ssh_prompts.rs`) publishes
    `connection.sshPrompt` (id, name, instructions, prompts with `echo`) and waits up to 5 minutes
    for `POST /api/v1/sshPrompts/{promptId}/answer` (Tauri `answer_ssh_prompt`; `null` cancels);
    `connection.sshPromptClosed` closes the dialog. A wrong answer count or unknown id is a 404.
    Frontend: `answerSshPrompt` in the four clients, `requests.sshPrompt` slice, `SshPromptDialog`
    (hidden input unless `echo`; Enter submits). Tests: two-round login, cancel (Rust), dialog and
    event handler (vitest). Nothing is stored.
  - Host probe through jump hosts: `SshSession::probe_chain` probes the first hop whose key is not
    trusted (logging in to trusted hops to reach the next); `HostKeyProbeDto` carries `hop`
    (connection id + name); accepting trusts the key under that hop's known-hosts key and its own
    policy. The editor names the hop. A connect that fails on a hop's key ends in the same
    host-key status, so the probe then names it; the raw `SshError` text still does not name the
    hop (the error enum has no hop field; the dialog does).
  - `~/.ssh/config` import: `GET /api/v1/sshConfig` (preview) and `POST /api/v1/sshConfig/import`
    (Tauri `preview_ssh_config_import`/`import_ssh_config`) read the file on the backend host
    (1 MiB cap, `Include` globs relative to `~/.ssh`). Hosts are matched to saved SSH connections by
    name = alias: new ones are created (key file as a `privateKeyPath` secret, else the agent),
    existing ones get host, port, user, certificate and jump updated and keep their login and
    secret (a passphrase cannot be read back). `ProxyJump` uses the nearest hop when it is a host
    in the file or a saved connection; an unknown hop is flagged and left out. Panel in the
    connections dialog with a tick box per host. Tests: planner unit tests, an end-to-end import and
    re-import, panel tests.
  - **Not done:** the SSH agent offering certificates (not attempted; the task only asks for key
    files with a `-cert.pub`); `ProxyJump` chains longer than one hop only link the nearest hop (the
    outer hops keep whatever their own connection says).
