# 0539 Quick sharing: QR code to any device, and share links

Status: open
Priority: medium
Subsystem: backend, frontend, desktop, remote
Depends on: 0453, 0521

## Context
0453 (open) sends files between Procyon instances on the local network. Two common sharing cases
remain:
- **To a device without Procyon** (a phone, a colleague's laptop): today that means email, a cloud
  folder or a cable.
- **A link** to a file that is already on S3, OneDrive or behind fm-server. The S3 provider can
  presign requests, OneDrive can create share links (0507), and fm-server could serve expiring
  links, but there is no "Share" action that offers any of them.

## Acceptance Criteria
- One **Share** action on a selection, offering what applies:
  - **QR code (local network)**: Procyon serves the selection over HTTPS on the LAN for a limited
    time (default 15 minutes) at a URL with an unguessable token, and shows it as a QR code and text.
    The phone's browser downloads files (folders as streamed ZIP) and can optionally **upload** back
    ("receive mode"). Uploads go through the operation engine with conflict choices. A self-signed
    certificate pinned through the QR URL fragment, or plain HTTP with an explicit warning; the
    choice is recorded in the task before implementation.
  - **Provider link**: S3 presigned URL with a chosen expiry; OneDrive `createLink` (0507); copied
    to the clipboard.
  - **fm-server link**: an expiring, read-only, path-scoped link (0521's scoped tokens), revocable
    from a "Shared links" list.
  - **System share sheet** on macOS/Windows (AirDrop, Mail, Nearby Share) for local files.
- Every share is listed with what, to where and when it expires, and can be stopped early. LAN serving
  stops when Procyon quits.
- Off by default; the firewall prompt and the LAN exposure are explained the first time.
- Tests: LAN server serves only the shared files, refuses other paths and expired tokens; presign
  expiry; fm-server link revocation.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions. Reuses 0453's discovery and transfer
  pieces where they fit; this task adds the browser-only receiver and links.
