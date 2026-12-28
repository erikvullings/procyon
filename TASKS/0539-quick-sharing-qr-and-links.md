# 0539 Quick sharing: QR code to any device, and share links

Status: in_progress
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

## Start here
- LAN transfer task: `TASKS/0453-local-network-transfer.md` (discovery, pairing); reuse its pieces if
  done, otherwise implement only what this task needs.
- S3 presigning: `crates/fm-vfs-s3/src/provider.rs` (presign duration ~63).
- OneDrive links: 0507 step 3. Server scoped tokens: 0521 step 4.

## Steps
One PR each: Share menu + provider links, fm-server links, LAN QR share, receive mode, system share
sheet.
1. "Share" action listing the options that apply to the selection (provider links only for files on
   that provider; LAN share for any readable files; system share only for local files).
2. S3: presigned GET URL with expiry choice (1 h, 1 day, 7 days max); copy to clipboard.
3. fm-server: `POST /shares { paths, expires }` → read-only link using a path-scoped token;
   `GET /shares` lists; `DELETE /shares/{id}` revokes.
4. LAN QR (desktop only): start an axum listener on a random port bound to the LAN interface,
   serving only the shared files under `/s/<token>/`; folders as streamed ZIP; default lifetime
   15 minutes; stop on expiry, on "Stop sharing" and when Procyon quits. Decision: plain HTTP with an
   explicit "anyone on this network who sees the code can download" warning (phones reject
   self-signed certificates); record this decision in Agent Notes.
5. Render a QR code (`qrcode` crate → SVG) and the URL as text.
6. Receive mode: an upload form on the same page; uploads go to a chosen folder through the operation
   engine with conflict choices.
7. System share sheet: macOS `NSSharingServicePicker`, Windows `DataTransferManager`; Linux: not
   available.
8. A "Shared now" list with what, where, expiry and a stop button.

## Verify
- Tests: LAN server serves only shared paths, refuses other paths and expired tokens; S3 presign
  expiry encoded; fm-server share revocation.
- `cargo nextest run -p fm-application share`, `-p fm-server`; `pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/actions`; `pnpm run lint`

## Model guidance
Recommended: **stronger model + human review**. Reason: opens a listener on the local network; token scoping and path restriction are security-critical.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions. Reuses 0453's discovery and transfer
  pieces where they fit; this task adds the browser-only receiver and links.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 (Claude): first slice. S3 presigned links through the existing "Copy share link" action (1 h / 1 day / 7 days; files only). OneDrive links existed (0507). Open: fm-server `/shares` links and list, LAN QR share (needs a QR crate: a new download, not yet approved), receive mode, system share sheet, one "Share" entry offering all of them, "Shared now" list.
- 2026-12-28 (Claude): LAN QR share (desktop). `apps/fm-desktop/src-tauri/src/lan_share/` (in the host app: libraries may not depend on axum/hyper), `features/lan-share/`, action "Share by QR code...". **Decision: plain HTTP** with a warning in the dialog (phones reject self-signed certificates). 128-bit token, items addressed by number so no client path exists, LAN peers only, symlinks left out, folders as streamed ZIP (stored), default 15 min, stop cuts running downloads, at most 8 shares. `qrcode` crate added with the person's approval. My review, gaps: no limit on connections or concurrent downloads; binds the default-route IPv4 only; never tried from a real phone or on Windows/Linux; dialog tried against the mock. Needs a person's security sign-off before release.
  Still open: receive mode, fm-server `/shares`, system share sheet, one "Share" entry, a test for the cursor fallback in `dialogs-wiring.ts`.
- 2026-12-28 (Claude): code review findings fixed: a cut-off or incomplete download ends in an error; limits on connections per device and concurrent downloads; non-local selections are refused up front; the dialog opens without a selection so shares can be stopped; S3 transport errors no longer carry signed URLs.
- 2026-12-28 (Claude): remaining parts built. **Share...** is the one action (`features/share/`), offering QR page, system share menu, provider link or server link as they apply. **Server links** (`apps/fm-server/src/{shares.rs,routes/shares.rs}`): `POST/GET /api/v1/shares`, `DELETE /api/v1/shares/{id}`, public pages under `/api/v1/shared/{token}/`; 128-bit token (not 0521's signed tokens: a registry is needed to list and revoke anyway), local files within the accessible roots, re-checked per download, at most 30 days, redacted from logs, in memory (a restart ends all links). **Receive mode** (desktop, `lan_share/receive.rs`): raw `PUT` per file into a private staging folder, then a Move operation; keep both or skip only (no Ask, no replace); 1000 files / 16 GiB per share. Skipped files stay in the temporary folder. **System share sheet**: `fm-platform-{macos,windows}/src/share.rs`; neither has been tried by hand, Windows only type-checked. Never tried: a real phone, a server behind a reverse proxy.
- 2026-12-28 (Claude): review of the above, fixed: uploads may not be hidden files; an upload is confirmed only once moved into place (409 when skipped, nothing left staged); free-space check, idle limits and per-device transfer limits; a revoked or unread server download frees its slot; links end with the creating device's access; running shares stay reachable from any location. Deviations kept: provider links and system shares are not listed (nothing here can stop them); LAN shares and server links are listed separately (they belong to different hosts). Open: a person's security sign-off.

