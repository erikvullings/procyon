# 0558 Import secrets into the vault

Status: done
Priority: medium
Subsystem: backend, frontend, security
Depends on: 0555

## Context
The user asked for import from Edge, Chrome, Firefox, the macOS keychain, the git credential
store and authenticator apps (2026-12-24).

## Acceptance Criteria
- Import into an unlocked vault from a file the user picks, with a preview (counts, types,
  duplicates, rejected rows) before anything is written.
- Password CSV from Edge, Chrome, Firefox and the macOS Passwords app becomes `website` items.
- `~/.git-credentials` becomes login items.
- Authenticator entries: `otpauth://` lists and the export files of at least Aegis and 2FAS;
  Google Authenticator `otpauth-migration://` links. Encrypted exports are refused with a reason.
- Importing twice adds no duplicates; existing items are not overwritten silently.
- The user is told the source file is plain text and should be deleted.
- No imported secret reaches logs, events or error messages.
- Works in the Tauri and HTTP hosts and the mock; strings in all 8 locales.

## Implementation Notes
- Parsers in `crates/fm-vault`, pure and tested with fixtures of made-up data.
- Verify every export format against the vendor's documentation or a real export first; the
  formats named above are unverified.
- One save for the whole import, not one per item.
- Reading `osxkeychain` git entries or other Keychain items directly is out of scope unless
  asked: it prompts per item. QR image scanning is out of scope.

## Model guidance
Recommended: stronger model plus security review (secret handling).

## Agent Notes
- 2026-12-24 claude: task created from the user's questions after first use of 0555. Nothing built.
- 2026-12-24 claude: implemented. Parsers in `crates/fm-vault/src/import/`; preview then import with a
  content digest in `crates/fm-application/src/vault/import.rs`; panel in `vault-panels.ts`.
  Formats checked against source: Chromium and Firefox CSV writers, Aegis `docs/vault.md`, 2FAS
  `BackupContent`/`BackupService`, dim13/otpauth `migration.proto`, git-credential-store docs.
  Apple Passwords columns come from Bitwarden's Safari importer; Edge was not checked.
- Not tried with a real export of any program; all fixtures are made up. The file is chosen by
  typing its full path, as for the vault file.
- 2026-12-24 claude: the typed path was replaced by a file picker (user feedback): the host gets the
  file's text, reads no path, and the preview digest is gone.
