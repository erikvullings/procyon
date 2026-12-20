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

## Start here
- `crates/fm-application/src/operations/operation_planner/copy_item.rs` (`preserve_metadata` only for
  the same endpoint).
- Providers: `crates/fm-vfs-sftp/src/provider.rs`, `crates/fm-vfs-ftp/src/provider.rs`,
  `crates/fm-vfs-webdav/src/provider.rs`, `crates/fm-vfs-onedrive/src/provider.rs`,
  `crates/fm-vfs-s3/src/provider.rs`, `crates/fm-vfs-local/src/lib.rs`.
- Capability flags: `crates/fm-vfs/src/provider.rs` (`SET_TIMESTAMPS`).

## Steps
One PR per provider, then one PR for the copy change.
1. SFTP: implement `set_modified_time` with `SETSTAT` (`mtime`, `atime`); advertise `SET_TIMESTAMPS`.
   Test against the `fm-ssh` fixture.
2. FTP: `MFMT YYYYMMDDHHMMSS path` when `FEAT` lists it; advertise only then.
3. WebDAV: send `X-OC-Mtime: <unix seconds>` on PUT when the server is Nextcloud/ownCloud (detected in
   0508); otherwise do not advertise.
4. OneDrive: set `fileSystemInfo.lastModifiedDateTime` in the upload session item or with a `PATCH`
   after upload.
5. S3: write `x-amz-meta-mtime` (Unix seconds, rclone convention) on upload; read it back in listing
   as the modification time when present.
6. Copy: set `preserve_metadata` to "timestamps" for cross-provider copies when the destination has
   `SET_TIMESTAMPS`; add a per-operation option "keep modification times" (default on).
7. Local → local: copy xattrs (`xattr` crate), birth time (macOS `setattrlist`), POSIX ACLs where
   supported; failures become warnings in the operation summary.

## Verify
- Per provider: round-trip test local → provider → local keeps mtime within the provider's
  resolution (document the resolution in the test name).
- `cargo nextest run -p fm-vfs-sftp`, `-p fm-vfs-ftp`, `-p fm-vfs-webdav`, `-p fm-vfs-onedrive`,
  `-p fm-vfs-s3`, `-p fm-application copy`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete and remote reviews.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
