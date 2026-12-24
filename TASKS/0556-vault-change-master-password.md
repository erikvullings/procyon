# 0556 Change the vault's master password

Status: done
Priority: medium
Subsystem: backend, frontend, security
Depends on: 0555

## Context
The vault's password cannot be changed (user question, 2026-12-24).

## Acceptance Criteria
- From an unlocked vault, change the password by giving the current one and the new one twice.
- A wrong current password changes nothing and is delayed like a failed unlock.
- The file is re-encrypted atomically; a file changed elsewhere is not overwritten.
- No copy that the old password still opens is left behind without the user knowing: the `.bak`
  is rewritten or removed, and the UI says that synced or backed-up copies keep the old password.
- Works in the Tauri and HTTP hosts and the mock; strings in all 8 locales.

## Implementation Notes
- `Vault` and `Vault::backup_path` in `crates/fm-vault/src/vault.rs`; `VaultService` in
  `crates/fm-application/src/vault/`.
- The HTTP route needs the same transport guard as unlock.
- If 0557 is done, update or remove the stored Keychain entry.

## Model guidance
Recommended: stronger model plus security review (secret handling).

## Agent Notes
- 2026-12-24 claude: task created from the user's questions after first use of 0555. Nothing built.
- 2026-12-24 claude: implemented. `Vault::change_password` (fm-vault) removes the `.bak`, writes the
  file under the new password, then writes a new `.bak`; `VaultService::change_password`
  (`crates/fm-application/src/vault/key_store.rs`) shares the unlock turn and delay, and updates a
  Keychain entry. Route `POST /api/v1/vault/change-password`, Tauri command, panel in
  `vault-panels.ts`. Copies elsewhere keep the old password; the UI says so.
