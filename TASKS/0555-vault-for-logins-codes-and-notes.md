# 0555 Vault for logins, authenticator codes and private notes

Status: open
Priority: medium
Subsystem: backend, frontend, security
Depends on: none

## Context
Request (2026-12-23): a simple vault, a small key store. One simple TOML or YAML file with a GUI
that holds different kinds of items:

- Login accounts (username, password) for computers
- Login accounts for websites
- Authenticator codes (perhaps also acting as an authenticator app) and recovery codes
- Personal notes
- Other useful item types

This is the person's own data. It is separate from `fm-credentials`, which holds the secrets
Procyon uses for its own connections.

## Proposed design
To confirm before building; these go beyond the request.

- **Encrypted at rest** (confirmed). The content is TOML, but the file on disk is encrypted as a whole with a
  master password. A plain-text file of passwords and TOTP seeds is readable by every process,
  backup and sync client. Proposal: the `age` format with a passphrase (`vault.toml.age`), so the
  file stays usable without Procyon (`age -d`).
- **TOML, not YAML:** the Rust YAML crate `serde_yaml` is unmaintained, and YAML's implicit typing
  can turn a password such as `no` or `0123` into another value.
- **User-chosen location**, so it can live in a synced folder. No sync service of its own.
- **Item types**, each with id, title, tags, notes, custom fields, created and changed times:
  - `computer`: host, user, password, protocol, optional link to a saved connection
  - `website`: URLs, user, password, optional TOTP and recovery codes
  - `totp`: secret, issuer, account, algorithm, digits, period
  - `note`: free text (Markdown)
  - Further suggestions: `wifi` (SSID, password), `apiKey` (service, key, expiry), `sshKey`
    (private key, passphrase), `license` (software, key), `card` (payment card), `identity`
    (passport, ID, driving licence numbers, expiry)

## Acceptance Criteria
- Create, unlock and lock a vault; a wrong password fails without changing the file.
- Add, edit, delete and search items of at least `computer`, `website`, `totp` and `note`, with
  recovery codes that can be marked as used.
- Secrets are hidden until revealed; copy to clipboard clears it again after a timeout.
- TOTP items show the current code and remaining seconds (RFC 6238 test vectors pass); add by
  pasting an `otpauth://` URI or the Base32 secret.
- A password generator (length, character classes).
- Auto-lock after idle time and when the app quits.
- Saves are atomic and keep the previous version; a file changed elsewhere (sync) is not
  overwritten silently; unknown fields and item types survive a round trip.
- Works the same in the Tauri and browser hosts.
- No secret reaches logs, events, search results, the semantic index, previews, crash reports or
  the agent's tools.

## Out of scope (follow-up tasks if wanted)
- Browser extension or autofill
- Phone app, own sync service, sharing between people
- Import from other password managers (CSV, KeePass, 1Password, Bitwarden)
- Scanning QR codes, unlock with Touch ID or Windows Hello
- Passkeys

## Implementation Notes
- New library crate (e.g. `crates/fm-vault`): item model, file format, encryption, TOTP,
  generator. No Axum or Tauri dependency (spec §3).
- `VaultService` in `crates/fm-application/src/`, with thin delegation from `FileManagerService`.
  The unlocked vault lives in the backend. Item lists carry no secrets; one secret is fetched per
  reveal or copy.
- Thin Axum handlers and Tauri commands; regenerate the API client (`pnpm api:generate`).
- UI in `frontend/src/features/vault/`, state in the Meiosis tree (secrets not kept there),
  strings in all 8 locales, mock client support.
- In server mode secrets cross HTTP: require authentication and TLS or loopback; see 0521.
- Key derivation, atomic encrypted writes and file locking exist in
  `crates/fm-credentials/src/encrypted_file.rs` (0522); reuse the patterns.
- Keep secrets in `zeroize`/`secrecy` types.
- Offering the authenticator code on the same machine as the password weakens two-factor login;
  say so in the UI when TOTP is added to a `website` item.

## Model guidance
Recommended: stronger model plus human security review (encryption and secret handling).

## Agent Notes
- 2026-12-23 claude: task drafted from the request. Nothing implemented. Encryption, the `age`
  format, TOML over YAML and the extra item types are proposals, not yet confirmed.
- 2026-12-23 claude: user confirmed: the vault stays encrypted (no plain-text mode).
