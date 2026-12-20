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

## Agent Notes
- 2026-12-20 claude: drafted from the remote review. Lower priority than fixing the existing
  providers (0504–0508).
