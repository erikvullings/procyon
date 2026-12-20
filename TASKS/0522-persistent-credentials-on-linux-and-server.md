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
