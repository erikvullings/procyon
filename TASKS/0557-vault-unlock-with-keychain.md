# 0557 Unlock the vault with the macOS Keychain

Status: open
Priority: medium
Subsystem: backend, frontend, security
Depends on: 0555

## Context
The user asked whether the default macOS keystore can open the vault, or whether the password
must always be remembered (2026-12-24).

## Acceptance Criteria
- Opt-in per vault file: "Unlock with Touch ID / Keychain". Off by default.
- Reading the stored password requires user presence (Touch ID or the login password).
- The master password still works, and the UI says to keep it: the file opens elsewhere only
  with the password.
- Turning it off, or changing the password, removes or updates the entry; a stale entry falls
  back to the password prompt.
- Desktop only, and only where supported; other hosts do not show the option.

## Implementation Notes
- `crates/fm-credentials-macos` uses `set_generic_password`, which has no access control. A
  user-presence entry needs `SecAccessControl`; check what that requires for an unsigned or
  development build (entitlements, code signing) before designing further.
- The HTTP host must never read the entry: a browser client is not the person at the Mac.
- Windows Hello and the Linux secret service are follow-ups if wanted.

## Model guidance
Recommended: stronger model plus security review (secret handling).

## Agent Notes
- 2026-12-24 claude: task created from the user's questions after first use of 0555. Nothing built.
