# 0506 Server-side operations over SSH

Status: open
Priority: medium
Subsystem: backend, remote, operations
Depends on: 0504

## Context
On an SSH connection Procyon moves every byte through the client: copying a folder on the same
server downloads and re-uploads it (`SERVER_SIDE_COPY` is off because "no portable SFTPv3
primitive exists"), a checksum downloads the file, extracting a `.tar.gz` on the server downloads
the archive and uploads its contents, and searching a remote tree lists every directory. An SSH
connection can run commands, and OpenSSH ≥ 9.0 has the `copy-data` SFTP extension.

## Acceptance Criteria
- Per connection, "allow server-side commands" (off by default; on shows which commands Procyon may
  run). Commands are built from fixed templates with strict argument quoting, never from user text,
  and run with a timeout and cancellation (channel close).
- Same-server copy: SFTP `copy-data` when advertised; else `cp -a -- SRC DST` (or `cp -R -p` on
  BSD/macOS after `uname` detection). Progress by polling the destination size. Falls back to
  streaming when neither works.
- Checksums: `sha256sum`/`shasum -a 256`/`b3sum` (0495).
- Extract/create archives on the server: `tar`, `unzip`/`zip`, `7z` if present; shown as normal
  operations with the same conflict choices (target folder must be new or empty, else ask).
- Search on the server with `find` (names) and `grep -rl` (content) where available, streamed
  into the search results; listing fallback otherwise.
- Disk usage with `du`.
- Each server-side path has a fixture test against the `fm-ssh` test server, and a fallback test
  when the command is missing.

## Agent Notes
- 2026-12-20 claude: drafted from the remote-operations review.
