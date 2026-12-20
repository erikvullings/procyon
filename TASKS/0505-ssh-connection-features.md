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

## Agent Notes
- 2026-12-20 claude: drafted from the SSH review.
