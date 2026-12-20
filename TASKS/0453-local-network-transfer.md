# 0453 Local-network transfer between Procyon instances

Status: open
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
