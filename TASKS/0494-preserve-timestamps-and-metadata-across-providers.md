# 0494 Keep modification times and metadata when copying between providers

Status: open
Priority: medium
Subsystem: backend, operations, remote
Depends on: none

## Context
`copy_item.rs` sets `preserve_metadata` only when source and destination share one endpoint, on the
grounds that between backends "the source's metadata is not even expressible". The modification
time is expressible almost everywhere:
- SFTP: `SETSTAT` with `mtime`/`atime` (the provider leaves `SET_TIMESTAMPS` unset "until
  exercised");
- FTP: `MFMT` (RFC 3659 draft, widely supported);
- WebDAV: `X-OC-Mtime` on Nextcloud/ownCloud, otherwise a `PROPPATCH` of `getlastmodified` where
  allowed;
- OneDrive: `fileSystemInfo.lastModifiedDateTime` in the upload session or a `PATCH`;
- S3: user metadata (`x-amz-meta-mtime`, the rclone convention).
Losing mtimes makes every later sync or "copy newer" (`KeepNewer`) treat all files as changed, and
photo libraries lose their dates. Local → local copies also drop extended attributes, Finder tags,
ACLs and creation dates unless the clone path carried them.

## Acceptance Criteria
- A `set_modified_time` step at publish for every provider that can do it, advertised through
  `SET_TIMESTAMPS` once exercised against the fixtures (`fm-ssh` fixture, FTP fixture, WebDAV
  fixture with and without `X-OC-Mtime`, Graph fixture, S3 fixture). Listing reads the value back
  (S3 metadata, OC mtime).
- Cross-provider copies keep mtime by default; a per-operation option turns it off.
- Local → local: extended attributes (including Finder tags and quarantine), creation/birth time,
  POSIX ACLs where supported, and Windows alternate data streams (opt-in) carried across; failures
  are warnings, never silent.
- Directory mtimes are applied after their contents (already the pattern for local).
- Tests per provider: copy local → provider → local round-trips mtime to the second (or the
  provider's resolution, documented).

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete and remote reviews.
