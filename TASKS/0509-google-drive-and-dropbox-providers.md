# 0509 Google Drive and Dropbox providers

Status: open
Priority: low
Subsystem: backend, remote, frontend
Depends on: 0507

## Context
OneDrive, S3, WebDAV, SFTP and FTP are native providers; SMB goes through OS mounts (0102, 0111
frozen). Google Drive and Dropbox, the two other cloud drives most people have, are reachable only
through their desktop sync clients' local folders, which do not show cloud-only files without
downloading them (the same reason 0454 exists for OneDrive).

## Acceptance Criteria
- A Google Drive provider (Drive API v3, OAuth through `fm-auth-oauth`): My Drive, Shared with me,
  shared drives; names that are not unique within a folder are shown with a disambiguating suffix
  and kept stable by file id; Google Docs/Sheets/Slides exported on read (docx/xlsx/pptx or PDF,
  setting) and shown as such; resumable uploads; `changes` feed for watching; server-side copy;
  `md5Checksum` verification.
- A Dropbox provider (API v2): list/continue, upload sessions, `content_hash` verification, server
  copy/move, `list_folder/longpoll` for watching.
- Both follow the OneDrive provider's structure (resolver, fixture server, capability honesty) and
  pass the shared provider conformance tests.

## Start here
- Model provider: `crates/fm-vfs-onedrive/` (structure, resolver, fixture server, OAuth wiring through
  `fm-auth-oauth`).
- Provider trait: `crates/fm-vfs/src/provider.rs`; connection kinds: `crates/fm-connections/src/kind.rs`.

## Steps
1. Copy the OneDrive crate layout to `crates/fm-vfs-gdrive`. Implement in this order with fixture
   tests: list (`files.list` with `q='<id>' in parents and trashed=false`, `fields`, paging),
   metadata, download (`alt=media`, Range), resumable upload (`uploadType=resumable`), mkdir, rename,
   move (`addParents`/`removeParents`), trash, server copy (`files.copy`), `changes` for watching.
2. Duplicate names in one folder: show `name (2)`, `name (3)` ordered by created time; locations use
   file ids so the suffix is display-only.
3. Google Docs/Sheets/Slides: export on read (`files.export`) as docx/xlsx/pptx (setting: or PDF);
   shown with that extension; read-only.
4. Shared drives (`supportsAllDrives=true`, `drives.list`) and Shared with me (`sharedWithMe`).
5. Verify uploads with `md5Checksum`.
6. Repeat for Dropbox in `crates/fm-vfs-dropbox` (`files/list_folder`, `/continue`, upload sessions,
   `content_hash`, `copy_v2`/`move_v2`, `list_folder/longpoll`).

## Verify
- `cargo nextest run -p fm-vfs-gdrive`, `-p fm-vfs-dropbox`; provider conformance tests used by other
  providers; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the remote review. Lower priority than fixing the existing
  providers (0504–0508).
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
