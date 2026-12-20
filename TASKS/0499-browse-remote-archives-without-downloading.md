# 0499 Browse remote archives without downloading them

Status: open
Priority: medium
Subsystem: backend, archives, remote
Depends on: 0493

## Context
`ArchiveFileSystemProvider::resolve` makes sure `archive_path` is "always a real local file": an
archive on SFTP, WebDAV, S3 or OneDrive is copied into the session cache before it can be listed.
Opening a 20 GB ZIP on a server to see what is inside downloads 20 GB first. ZIP keeps its central
directory at the end, 7z its header at the end, ISO its directory near the start, and every remote
provider here supports `read_range`.

## Acceptance Criteria
- ZIP, 7z (unencrypted header) and ISO archives on a provider with `RANDOM_ACCESS`/`read_range` are
  listed by reading only the directory structures (a seekable reader over `read_range` with a small
  block cache).
- Reading one entry fetches only its byte range (stored entries) or its compressed range.
- Formats that need a full pass (tar.gz, solid 7z, RAR) show a clear "downloading x of y to list
  this archive" progress with cancel, instead of a silent wait.
- The block cache is bounded and shared with nested archives (0320).
- Tests with the S3 and SFTP fixtures: listing a 1 GiB ZIP reads less than 1 MiB (counting reader).

## Agent Notes
- 2026-12-20 claude: drafted from the archive review.
