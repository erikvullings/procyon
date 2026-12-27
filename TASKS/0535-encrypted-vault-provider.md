# 0535 Encrypted vaults (Cryptomator format) as a provider

Status: done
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
- 2026-12-26 claude: implemented (`fm-vfs-vault`, `EncryptedFolderService`, routes, Tauri commands,
  dialog, "Cryptomator vault…" command). Format notes: `docs/architecture/vault-format.md`.
  **Blocked on two things only a person can do:**
  1. Interop: no vault made by the official app is in the repo, and there is no known-answer vector
     for file names or directory paths, so byte compatibility of names is unproven. Create a small
     vault with Cryptomator (throwaway passphrase), commit it as a fixture, and open a
     Procyon-made vault in Cryptomator.
  2. Human sign-off of the security review below.
- 2026-12-26 claude: security review by a separate agent (read-only, code reading; not a human).
  No cryptographic or path-traversal defect found: AES-SIV key order and AD, header/chunk AAD,
  random nonces, config signature checked before claims, hostile decrypted names rejected, roots and
  secure transport on unlock/create/passphrase, no secrets in config or events.
  Fixed from it: copy/move inside a vault failed; a folder could move into itself; open streams
  survived a lock; scrypt memory was unbounded (now 1 GiB); SQLite viewing wrote cleartext to temp.
  Also fixed: unlocking with "remember" unticked silently forgot remembered keys.
  **Open, to decide before release:**
  - Lock moves only panes whose active tab is inside; background tabs, open viewers and converted
    previews keep what they already loaded. Sleep is noticed after waking, not before.
  - Saved tab locations (`vault://<id>/…`) keep cleartext path names after locking.
  - Unlock is process-wide: every authenticated server session can read an unlocked vault, and can
    reopen a remembered one.
  - Assistant tools can be pointed at a `vault://` folder and would send cleartext to the model.
  - `aes-siv` has no published audit that we know of.
  - Not checked: symlinks inside a vault folder pointing outside the accessible roots, MCP exposure,
    clipboard, operation journal contents.
- 2026-12-26 claude: differences from the plan: the recovery key is Procyon's own (Cryptomator's word
  list is GPL); no `dirId` cache; a vault inside a vault is refused.
- 2026-12-26 claude: official → Procyon interop proven: `tests/fixtures/official` (made by hand with
  the Cryptomator app) is checked name by name and byte by byte in `tests/interop.rs`. Still to do:
  open a Procyon-made vault in Cryptomator, and the sign-off.
- 2026-12-26 claude: fixes from first use. A vault was made in the home folder (the pane's folder),
  beside the person's files. Now: the backend refuses a non-empty or nested place (the dialog offers
  a subfolder), `inspect` finds the vault at or above a folder, an unlocked one offers Open/Lock,
  known vault folders get an icon, and a new recovery key can be saved to the person's vault (0555).
- 2026-12-27 claude: second round from use: an empty folder under the cursor is the create target;
  `vault://` locations are named after their folder (tab, path bar, window title); locking also
  closes hidden tabs inside the vault (this narrows the first open point above: open viewers and
  previews still keep content); saving the recovery key by button closes the dialog.
- 2026-12-27 claude: third round: entering a vault folder redirects to `vault://` or asks for the
  passphrase (`onLockedVault`, push navigations only, detected from the listing); the path bar shows
  the folders above the vault and `..` leads out; after unlock the other pane follows; lock goes to
  the parent; recovery-key notes are dated, so two keys for one folder can be told apart. Gaps: a
  restored tab still on the raw folder lists ciphertext; ciphertext can no longer be browsed in
  Procyon (deliberate, from use). Desktop app not tried.
- 2026-12-27 claude: fourth round: user confirms the vault works in Procyon and opens in the
  official Cryptomator app. Added: passphrase autofocus, "Unlock with keystore" (default on Enter
  when the field is empty), Lock/Unlock in the context menu (`vault-menu.ts`). Alongside: the
  palette's recently used list is persisted and records every palette command (10 shown);
  checkbox geometry now lives only in `themes/checkboxes.css`.
- 2026-12-27 claude: sign-off from the user: fix the assistant access, accept the other open points
  (content kept by open viewers and previews after a lock, cleartext names in saved tabs,
  process-wide unlock, unaudited `aes-siv`). Fixed: model-fed services read through
  `ProviderRegistry::without(vault)` (chat and terminal assistant, headless runs, notes, lessons,
  semantic indexing and summaries, knowledge, photos, watched folders, filing, image references).
  A feature that sends file contents to a model must use `model_files`, not `providers`.
