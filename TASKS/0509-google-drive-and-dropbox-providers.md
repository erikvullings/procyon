# 0509 Google Drive and Dropbox providers

Status: in-progress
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
- 2026-12-21 claude: **groundwork only: two new crates with the network-free rules; no provider yet.** Status in-progress.
  - `fm-vfs-dropbox` (layer 2, only `sha2`): `ContentHasher` / `content_hash`, Dropbox's
    `content_hash` (SHA-256 over the per-4-MiB-block SHA-256 digests), incremental, independent of
    chunking. Tests: empty file, single block, three blocks with odd chunking, exactly one block.
  - `fm-vfs-gdrive` (layer 2, no dependencies): `disambiguate` (duplicate names get ` (2)`, ` (3)`
    before the extension, by creation time then id, skipping numbers a real file uses),
    `export_format` / `exported_name` (Docs/Sheets/Slides to docx/xlsx/pptx or PDF, drawings to
    PDF, others `None`). 6 tests. Both crates are registered in the workspace and the
    architecture layer list.
  - **Not done:** every provider: OAuth wiring, resolver, fixture server, listing, download,
    resumable/session uploads, mkdir/rename/move/trash, server copy, change feeds/long-poll,
    shared drives and Shared with me, connection kinds in `fm-connections`, registration in
    `build.rs`, conformance tests, UI.
- 2026-12-22 claude: **Google Drive provider written and tested at crate level; not connected to the app yet.** Status in-progress.
  - `fm-vfs-gdrive`: `GoogleDriveFileSystemProvider` (Drive API v3) with `DriveConnectionResolver`
    (token seam), an in-process fixture (`fixture::DriveFixture`: list/paging, get/media with
    Range, export, create, patch (rename/move/trash), delete, drives, shared-with-me, resumable
    sessions) and 27 contract tests. Done: root with My Drive, Shared with me and shared drives;
    listing across pages; duplicate names numbered; Google Docs/Sheets/Slides shown as
    docx/xlsx/pptx or pdf (setting via the resolver) and exported on read, read-only; whole and
    ranged downloads; mkdir; rename and move (`addParents`/`removeParents`); trash and permanent
    delete; resumable upload in 8 MiB pieces with known or unknown size, replace in place, size
    check and `md5Checksum` verification; `native_hash` (MD5); `commit_copy`/`discard_copy` so the
    shared copy engine works; 429/503 retry; the token only goes to the API host.
  - **Deviation from the task text:** locations hold display names (the numbering is stable by
    creation time then id), not file ids, so `Location::name()`, parents and sorting keep working
    everywhere. Cost: a path of depth n lists n folders, with no cache yet.
  - **Not done:** connection kind and sign-in (OAuth through `fm-auth-oauth` needs a Google Cloud
    OAuth client id, which is a decision for the owner), registration in `build.rs`, the
    connection form, `server_side_copy` (`files.copy`), the `changes` feed for watching, shortcuts,
    a path-to-id cache, and Dropbox.
- 2026-12-22 claude: **Dropbox provider written and tested at crate level; not connected to the app yet.** Status in-progress.
  - `fm-vfs-dropbox`: `DropboxFileSystemProvider` (API v2) with `DropboxConnectionResolver`, an
    in-process fixture (`fixture::DropboxFixture`) and 14 contract tests next to the existing
    `ContentHasher` tests. Done: listing with `list_folder` and `/continue` cursors; metadata;
    whole and ranged downloads (`Dropbox-API-Arg` escaped to ASCII, so Unicode names work);
    `create_folder_v2`; `move_v2` for rename and move (folder trees included); `delete_v2` (kept
    recoverable by Dropbox, so a permanent delete is refused like OneDrive); server-side copy
    (`copy_v2`) with `commit_copy`/`discard_copy`; uploads as one request or an upload session
    (`start`, `append_v2`, `finish`, 8 MiB pieces, known or unknown size), size check, and the
    returned `content_hash` compared with `ContentHasher` over the bytes written; 429/503 retry.
  - **Not done:** connection kind and sign-in (needs a Dropbox app key from the owner),
    registration in `build.rs`, connection form, `list_folder/longpoll` watching, `native_hash`
    (no Dropbox variant in `fm_vfs::HashAlgorithm` yet), team/shared-folder namespaces.
