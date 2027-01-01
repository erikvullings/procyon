# 0568 Password generator command

Status: done
Priority: medium
Subsystem: frontend
Depends on: none

## Context
The user often searches the web for a strong password generator.

## Acceptance Criteria
- A "Generate password" command in the command palette; works without a vault.
- Options: length (default 20), character classes, avoid look-alike characters.
- Copy marks the clipboard as secret (hidden from clipboard managers where the platform can); the password is never saved or logged.
- Desktop and browser; i18n.

## Implementation Notes
- Reuse `fm_vault::generate_password` (`crates/fm-vault/src/generator.rs`, `PasswordOptions`), already exposed by `VaultService::generate_password`; add the look-alike option there.
- Secret copy: `apps/fm-desktop/src-tauri/src/secret_clipboard.rs`.

## Agent Notes
- 2027-01-01: Written from a design interview with the user; decisions above are agreed. Not started.
- 2027-01-01: Done. "Password" tool in the Toolbox (0567), action `client.generatePassword`. Reuses the vault generator (new `avoid_look_alikes`) and `secretClipboard` (concealed on macOS/Windows, cleared after 30 s). Password lives only in the tab's controller.
- Platform limits: a browser cannot mark the copy secret, and closing the page within 30 s leaves it on the clipboard; Linux desktop has no concealed marker. A non-loopback server without TLS refuses to generate (`require_secure_transport`); its message is shown.
