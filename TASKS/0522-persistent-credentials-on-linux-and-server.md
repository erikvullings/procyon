# 0522 Persistent, protected credentials on Linux and in fm-server

Status: in-progress
Priority: high
Subsystem: backend, desktop, server, security
Depends on: 0103

## Context
`build_credential_store()` gives macOS the Keychain and Windows the Credential Manager. Every other
target, the Linux desktop and `fm-server` on Linux included, gets `InMemoryCredentialStore`. So on
Linux every saved SSH/FTP/WebDAV password, S3 key and OneDrive refresh token is gone after a
restart, and each connection asks again. A person who saves a password is not told it won't
persist.

## Acceptance Criteria
- Linux desktop: a Secret Service store (GNOME Keyring, KWallet ≥ 5.97, KeePassXC) through a
  pure-Rust client (e.g. `oo7` or `secret-service`), with items labelled and attributed per
  connection. Falls back with a visible warning when no Secret Service is running.
- fm-server (any OS, headless): an encrypted file store in the app data folder (owner-only
  permissions), key from the OS keyring when one is reachable, otherwise from a passphrase given at
  startup or through an environment variable or file (`FM_CREDENTIALS_KEY_FILE`). In-memory stays
  available as an explicit option.
- The connections UI says where a credential is stored ("Keychain", "Secret Service", "encrypted
  file", "this session only").
- Migration: credentials held in memory are offered for saving once a persistent store appears.
- Tests: Secret Service store against a test D-Bus session in Linux CI; encrypted file store
  round-trip and wrong-key failure.

## Start here
- `apps/fm-desktop/src-tauri/src/credentials.rs` and `apps/fm-server/src/credentials.rs`
  (`build_credential_store`, in-memory on Linux/other).
- Store trait: `crates/fm-credentials/src/store.rs`; in-memory: `crates/fm-credentials/src/memory.rs`.

## Steps
1. Add `SecretServiceCredentialStore` in `crates/fm-credentials/src/secret_service.rs` (Linux only,
   `oo7` crate): items with attributes `{ application: "procyon", id: <credential id> }` and label
   `Procyon: <connection name>`. Unlock prompts are handled by the service.
2. Desktop Linux: use it in `build_credential_store()`; if the service is unavailable, fall back to
   in-memory and emit a warning event shown once in the UI.
3. Add `EncryptedFileCredentialStore` in `crates/fm-credentials/src/encrypted_file.rs`: one file
   `credentials.enc` (mode 0600), XChaCha20-Poly1305 per record, key from (in order) the OS keyring,
   `FM_CREDENTIALS_KEY_FILE` (32 random bytes, base64), or a passphrase via Argon2id.
4. fm-server: use the encrypted file store by default on all OSes; `--credentials memory` keeps
   today's behaviour.
5. Add `storage_kind()` to the store trait; the connections UI shows it per credential.
6. When a persistent store appears and in-memory credentials exist, offer to save them.

## Verify
- Linux CI test with a session D-Bus (`dbus-run-session` + `gnome-keyring-daemon --unlock`).
- Encrypted store: round trip, wrong key fails, file mode is 0600.
- `cargo nextest run -p fm-credentials`, `-p fm-server`, `-p fm-desktop`; `pnpm run lint`

## Model guidance
Recommended: **stronger model + human review**. Reason: credential storage and encryption at rest; key handling mistakes expose every saved password.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: drafted from the credentials review. Pairs with 0496 (Linux platform adapter).
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: partly implemented. Done: `CredentialStore::storage_kind()` (Keychain,
  Credential Manager, Secret Service, encrypted file, session); `EncryptedFileCredentialStore`
  (XChaCha20-Poly1305 per record with the reference as AAD, Argon2id or 32-byte key file, sealed
  check record so a wrong key fails on open, atomic 0600 writes; round-trip, wrong key, swapped
  record, mode tests); `SecretServiceCredentialStore` + `SecretServiceOrSession` (oo7, Linux only;
  compile-checked for `x86_64-unknown-linux-gnu`, NOT run against a D-Bus session); desktop Linux
  uses it and falls back to memory with a stderr warning; fm-server uses the encrypted file when
  `FM_CREDENTIALS_KEY_FILE` or `FM_CREDENTIALS_PASSPHRASE` is set (any OS), `--credentials memory`
  forces memory, otherwise native on macOS/Windows and memory (with warning) elsewhere. Not done:
  OS-keyring tier for the file key; connections UI showing the storage kind (needs a DTO field,
  OpenAPI regeneration and mock/tauri clients); offering to save in-memory credentials once a
  persistent store appears; Linux CI test with a session D-Bus. Needs human security review.
- 2026-12-20 claude: Review fixes: OS randomness for key/salt/nonce, a set-but-bad key now stops startup instead of falling back, key file readable by others is refused (unix), stale `.tmp` removed before the atomic write.
- 2026-12-20 claude: finished the open parts that can be done without a Linux desktop:
  - **Storage kind in the UI:** `RuntimeCapabilitiesDto.credentialStorage` (`keychain`,
    `credentialManager`, `secretService`, `encryptedFile`, `session`), read live from the store;
    OpenAPI and client regenerated; the connections manager shows one line saying where saved
    passwords live, with a warning style for `session`; refreshed when the manager opens (a lazily
    connected keyring may have fallen back since startup). Strings in all 8 locales.
  - **OS-keyring key tier:** `key_from_keyring` keeps the file's 32-byte key in a keyring item
    (reference in `credentials.key-ref`, not secret); a lost keyring item is an error, never a new
    key. `SecretServiceKeyedFile` (Linux) is what `fm-server` uses without a configured key: file
    key from the Secret Service, memory plus warning when there is none. macOS and Windows keep
    their native store (a keyring-keyed file would add nothing there).
  - **Cross-process lock:** the encrypted file takes an exclusive `flock` on `credentials.enc.lock`
    for the store's lifetime; a second process gets "another process is using this credentials
    file". Unix only; Windows has no lock yet.
  - **Linux CI:** `crates/fm-credentials/tests/secret_service.rs` (round trip, delete, key in the
    keyring) and a CI step running it under `dbus-run-session` + `gnome-keyring-daemon --unlock`
    with `PROCYON_TEST_SECRET_SERVICE=1` (missing service then fails instead of skipping).
    **Neither has run on Linux yet**; the first CI run decides. They skip on other hosts.
  - **Not done, on purpose:** "offer to save in-memory credentials once a persistent store
    appears". Memory credentials die at restart, so the case only exists within one session, after
    a Secret Service falls back and later appears; it needs a migration path between two live
    stores and a UI prompt, for a rare case. Say if it is wanted.
  - Not done: the desktop does not fall back to the encrypted file when there is no Secret Service
    (it uses memory and warns); v1-token generic 401 and the `.expect` calls in `main.rs` belong
    to 0521's notes, not here.
  - Still needs a person's security review before release.
- 2026-12-20 claude: review fix: only an unreachable Secret Service falls back to memory; a lost
  key, a locked or damaged file now fails the credential operation instead of silently going
  session-only. Open from review (low): key-ref file written non-atomically and check-then-write
  (two first starts could create two keyring items); no lock on Windows; `restore` leaves recreated
  parent folders after a failed NOREPLACE rename; `credential_storage_dto` could live in
  `platform_mapping.rs`; the UI shows the intended kind until the first credential use.
- 2026-12-22 claude: security review (code review agent) signed off encryption at rest. Fixed: the
  key reference is published atomically and never over another start's; the file lock works on
  Windows too. Open: agent `exec` children inherit `FM_CREDENTIALS_PASSPHRASE` (strip it in
  `agent_host/exec.rs`; use a key file meanwhile).
- 2026-12-30 claude: **passphrase leak closed.** On Unix `fm-server` re-execs itself once without
  `FM_CREDENTIALS_PASSPHRASE`, passing it on stdin (`credentials::hide_passphrase`), so neither
  inheritance nor `/proc/<pid>/environ` shows it to the terminal, agent commands, MCP servers or git
  hooks. Those three spawn sites also drop the variable (the only guard on Windows, where git hooks
  still inherit it). A key file stays readable by the same user: no protection against programs the
  server runs.
  Open: the offer to save session-only credentials once a persistent store appears (owner to say if
  wanted); a person's security sign-off; the Secret Service CI step has not run since it was added
  (skipped whenever the Linux test step failed).
- 2026-12-31 claude: owner wants a store on Linux too, plus offering to save session passwords.
  Done: `FallbackStore` (`fallback.rs`) holds them in memory while the Secret Service or keyring-held
  key is unreachable, retries (30 s limit, 10 s pause after a failure) and the connections manager
  offers "Save them now" (`POST /api/v1/runtime/credentials/save`, `save_session_credentials`), same
  references. A headless server can take the file key from systemd
  (`$CREDENTIALS_DIRECTORY/procyon-credentials-key`, README); the variable is not passed to children.
  Review fixes: save holds no lock while the store works; delete against an unreachable store errors.
  Still session-only with neither. Owner could choose an auto-generated 0600 key file (file
  permissions only). Kernel keyring rejected: gone after reboot. Not tried on a real Linux desktop or
  under systemd; security sign-off and the Secret Service CI step still open.
- 2026-12-31 claude: owner approved an auto-created key file where there is no store at all.
  `key_file.rs`: `credentials.key` (0600) + `credentials-local.enc` in the data folder, desktop and
  server. Only "nothing provides the service" or "no session bus" counts as none
  (`secret_service::is_absent`); a service that crashes, hangs or refuses still means memory. The
  file stays readable once a store or a configured key appears. Review findings fixed. Protection is
  file permissions only (README). Not tried on a real Linux machine.
- 2026-12-31 claude: status kept in-progress. Commits `3bc32d94`, `9f63bec6`, `14e6481b` cover
  the fallback store, key file, passphrase hiding. Still open: security sign-off, Secret Service CI
  step, a real Linux desktop and systemd run.
