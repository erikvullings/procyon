# 0453 Local-network transfer between Procyon instances

Status: in_progress
Priority: medium
Subsystem: cross-cutting
Depends on: 0303

## Context
rustyfiles' "Ferry" sends files between devices on the local network (AirDrop-style): QUIC
with TLS 1.3, a six-digit pairing code, resumable transfers, per-file verification, off until
enabled. Moving files from a Mac to a Windows PC today needs a share, a cloud folder or a USB
stick.

## Acceptance Criteria
- Off by default; enabling it starts discovery (mDNS/DNS-SD) and a listener on the local
  network only.
- Pairing: one device shows a short code, the other enters it; the derived key pins the peer
  for later transfers (PAKE such as SPAKE2 or a Noise handshake with the code as PSK). Paired
  devices can be renamed and removed.
- Sending: drop or pick files and folders, choose a paired device; the receiver accepts or
  declines each offer (with an "always accept from this device" option) and chooses the folder.
- Transfers are encrypted, resumable after a dropped connection, verified per file, and show
  in the operations queue with the same conflict policies as local copies.
- Works macOS ↔ Windows ↔ Linux; the desktop host only (the browser host cannot listen on the
  user's LAN, which is stated).
- A documented protocol (`docs/lan-transfer-protocol.md`) with a version field.

## Implementation Notes
- Model the peer as a VFS provider for sending (destination) so the operation engine, journal
  and recovery (0299–0303) are reused rather than duplicated.
- Firewall prompts: explain before enabling; Windows needs a firewall rule for the listener.

## Agent Notes
- Security review before release: pairing, replay, path traversal on receive, size limits.
- 2026-12-20 claude: sharing with devices that don't run Procyon (QR code, browser receiver) and share links are in 0539.
- 2026-12-28 (Claude): implemented. `crates/fm-lan` (QUIC/TLS 1.3 with pinned self-signed certificates, SPAKE2 pairing with one guess per code, resumable verified transfers, mDNS), `fm-application/src/remote/lan_transfer.rs` (operations `lanSend`/`lanReceive`), desktop commands only, dialog "Send to another computer…", `docs/lan-transfer-protocol.md`. Decisions: own push protocol instead of a VFS provider, so a sender can never list or overwrite on the receiver; conflict choice is the receiver's, per offer (keep both, replace, skip). Loopback tests cover pairing, wrong/used codes, resume, conflicts, decline.
  Left before `done`: a person's security review before release (mine found and fixed: offers shown under the sender's self-chosen name, names matching the staging folder); never tried between two machines or on Windows/Linux (Windows firewall prompt unverified, no rule is added); dialog tried only against the mock. Missing: drag-and-drop, pause, undo, free-space check, cleanup of abandoned staging folders, per-item conflict prompts.
- 2026-12-28 (Claude): two-reviewer code review, findings fixed: resume no longer duplicates placed files; LAN operations take no scheduler slot (an unanswered send stalled every copy); staging folders are not sent on; one attempt per transfer at a time; `finished` with missing files fails; forgetting a device drops its offers; an unreadable `lan.json` is set aside; no-hard-link fallback cannot overwrite; dialog shows the save folder, renames paired computers, drops dead pairing codes. Accepted as is: any LAN device can use up a shown pairing code; a name that cannot be written elsewhere fails the whole send; folders always merge; abandoned staging folders stay.
- 2026-12-31 claude: status kept. Implemented per the README note. Open: a person's security review and a two-machine test.
