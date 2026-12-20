# 0535 Encrypted vaults (Cryptomator format) as a provider

Status: open
Priority: medium
Subsystem: backend, vfs, security, frontend
Depends on: 0522

## Context
People keep sensitive folders (ID scans, contracts, medical records) on OneDrive, S3 or a NAS, where
the provider can read them. Cryptomator's vault format is open, documented, audited and widely used,
with clients on every desktop and mobile platform. A vault is a folder of encrypted files with
encrypted names, so it can sit on any storage Procyon already reaches. Procyon's VFS makes a vault a
new provider stacked on top of an existing location, the way archives are.

## Acceptance Criteria
- Open a Cryptomator vault (format 8: `vault.cryptomator` JWT, `masterkey.cryptomator` with scrypt,
  AES-SIV for names, AES-GCM content in 32 KiB chunks) located on **any** provider; it appears as a
  location `vault://…` that every pane, viewer, search and operation can use.
- Create a new vault (passphrase plus recovery key shown once), change passphrase.
- The passphrase is asked per session; "remember" stores the derived key in the credential store
  (0522), never the passphrase in settings.
- Random-access reads by chunk (so viewers and thumbnails don't decrypt whole files); writes go to a
  temp file and publish atomically like other providers.
- Locking the vault (manually, on idle timeout, on sleep) drops keys from memory and closes panes
  inside it.
- Interoperability test: a vault created by Procyon opens in the official Cryptomator CLI/library
  fixtures, and a fixture vault from Cryptomator opens in Procyon.
- The crypto implementation uses audited crates (`aes-siv`, `aes-gcm`, `scrypt`); a security review
  note is recorded in the task before the first release.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
