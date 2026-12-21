# 0494 Keep modification times and metadata when copying between providers

Status: in-progress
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
- 2026-12-20 claude: **SFTP, FTP and local done; the rest open.** Status in-progress.
  - New `FileSystemProvider::set_modified_time(entry, unix_seconds)` (default: unsupported).
    Implemented for local (`File::set_times`), SFTP (`SETSTAT` atime+mtime, 32-bit seconds) and FTP
    (`MFMT`, answers unsupported when the server rejects the command with 500/501/502/504).
  - `CopyExecutor::keep_modified_time` runs after every publish of a copy that crossed endpoints:
    reads the source mtime with `inspect`, sets it, ignores "unsupported", logs (`tracing::warn`)
    any other failure without failing the copy. Not gated on `SET_TIMESTAMPS` because FTP cannot
    know in advance; that flag is therefore not advertised for SFTP/FTP.
  - Tests: local -> SFTP -> local keeps the mtime to the second (end to end through the operation
    engine against the `fm-ssh` fixture, which now applies `SETSTAT` times); FTP `MFMT` reaches the
    server in the expected `YYYYMMDDHHMMSS`.
  - **Not done:** WebDAV (`X-OC-Mtime`, `PROPPATCH`), OneDrive (`fileSystemInfo`), S3
    (`x-amz-meta-mtime` write and read-back in listings); the per-operation "keep modification
    times" option (the DTOs and UI are untouched, so it is always on); directory mtimes after their
    contents for cross-provider copies; local -> local xattrs, Finder tags, birth time, ACLs and
    alternate streams; a warning surfaced in the operation summary instead of a log line.
- 2026-12-21 claude: **WebDAV done.** `set_modified_time` sends `PROPPATCH` of `getlastmodified`
  (RFC 1123, whole seconds); 403/405/409/501 or a multistatus without a 200 propstat read as
  "unsupported" (Apache `mod_dav` protects the property), so the copy keeps the destination's time.
  The fixture stores and lists the date. Test: `a_copied_file_keeps_its_modification_time_through_proppatch`.
  Nextcloud's `X-OC-Mtime` on PUT is not used (needs the time before upload). Still open: OneDrive
  (`fileSystemInfo`), S3 (`x-amz-meta-mtime`), the per-operation option, directory mtimes, xattrs/ACLs.
- 2026-12-21 claude: **OneDrive, S3, the option, folder dates, warnings and local xattrs done.**
  Status in-progress only for the three local items below that cannot be done safely.
  - OneDrive: `set_modified_time` PATCHes `fileSystemInfo.lastModifiedDateTime` (whole seconds);
    the fixture applies it. Test: round trip to the second.
  - S3: `set_modified_time` copies the object onto itself with `x-amz-metadata-directive: REPLACE`
    and `x-amz-meta-mtime` (rclone's convention; objects over 5 GiB keep their upload time, other
    user metadata is replaced, Procyon writes none). `inspect` reads it back with a HEAD, so a
    copy out of S3 also keeps the date. A plain listing still shows the upload time: a HEAD per
    entry is too expensive. The fixture got HEAD and the metadata.
  - Option "Keep modification times" (default on): `keepModifiedTimes` in the start request, a
    tick box in the copy confirmation, remembered per viewer. Off keeps the time the destination
    assigned.
  - Folders: after their contents (`finish`), cross-provider folders get the source's date too
    (SFTP fixture applies it to directories now). A refusal there is logged.
  - A file whose date the destination refuses (any error but "unsupported") now completes with a
    warning (`modifiedTimeNotKept`, localised) instead of a log line; the copy stays published.
  - Local to local: extended attributes are copied for every streamed copy and for folders (macOS
    Finder tags, quarantine, Finder comment; Linux POSIX ACLs, capabilities, SELinux labels live
    in the same mechanism). One refused attribute is logged and skipped.
  - Tests: OneDrive and S3 round trips, option off, folder date, refused date warns, xattrs
    through the operation engine and unit tests.
  - **Blocked by the workspace's no-`unsafe` rule, not attempted:** macOS creation (birth) time
    (`setattrlist`), macOS ACLs, Windows alternate data streams and Windows ACLs. Each needs a
    platform call; a decision on a sanctioned wrapper crate is needed first.
