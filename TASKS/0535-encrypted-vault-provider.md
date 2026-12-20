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

## Start here
- Stacked provider pattern: `crates/fm-archive/src/lib.rs` (`ArchiveFileSystemProvider` wraps another
  location).
- Provider trait: `crates/fm-vfs/src/provider.rs`.
- Credential store (for the derived key): `crates/fm-credentials/src/store.rs`.
- Format spec: Cryptomator vault format 8 (docs.cryptomator.org, "Vault format"; copy the relevant
  parts into `docs/architecture/vault-format.md` before coding).

## Steps
1. New crate `crates/fm-vfs-vault`. Implement and unit-test the crypto first, with test vectors from
   the Cryptomator spec: scrypt KEK from passphrase + salt (N, r, p from `masterkey.cryptomator`);
   AES key-wrap unwrap of encryption and MAC keys; JWT (`vault.cryptomator`) signature check
   (HS256 with the concatenated keys); file name encryption (AES-SIV over the name with the parent
   directory id as associated data, base64url); directory id files (`dir.c9r`); content: 68-byte
   header (nonce + AES-GCM encrypted content key), then 32 KiB chunks each `nonce(12) | ciphertext |
   tag(16)` with chunk number + header nonce as associated data.
2. Read-only provider: list, stat, read (random access by chunk). Location scheme `vault://<id>/path`
   where `<id>` maps to the underlying location of the vault root.
3. Unlock dialog: passphrase; optional "remember on this device" stores the unwrapped keys in the
   credential store (never the passphrase).
4. Write support: create file, write (temp + publish), mkdir, rename/move (re-encrypt names), delete.
   Long names (> 220 chars encrypted) use `.c9s` shortening per spec.
5. Create vault: new keys, recovery key shown once, write `masterkey.cryptomator` and
   `vault.cryptomator`.
6. Lock: manual, idle timeout (setting, default 15 min), on system sleep; zeroize keys (`zeroize`
   crate) and close panes inside the vault.
7. Interop fixtures: commit a small vault created with the official Cryptomator app (with known
   passphrase) and test that Procyon reads it; test that a Procyon-created vault reads back with the
   same code path used for the fixture.

## Verify
- `cargo nextest run -p fm-vfs-vault`; `pnpm api:check`; `pnpm run lint`
- A security review note in Agent Notes before the first release (who reviewed, what was checked).

## Model guidance
Recommended: **stronger model + human review**. Reason: implements Cryptomator crypto; must match the spec byte for byte and needs a recorded security review.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
