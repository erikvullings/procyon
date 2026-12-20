# 0498 Archive creation: encryption, split volumes, formats, progress, any location

Status: open
Priority: medium
Subsystem: backend, frontend, archives
Depends on: none

## Context
`create_zip_archive` and `create_7z_archive` take local native paths only, always use Deflate (ZIP),
cannot encrypt, cannot split, and the operation ignores its progress reporter
(`archive.rs: _progress`). Creating a 5 GB archive shows no progress, cannot be paused, and cannot
read from or write to SFTP, OneDrive or another archive. Archive passwords are kept only for the
session.

## Acceptance Criteria
- Pack dialog options: format (ZIP, 7z, tar, tar.gz, tar.zst, tar.xz), compression level and method
  (Store / Deflate / Zstd for ZIP; LZMA2 for 7z), password with AES-256 (ZIP AES-256; 7z with
  optional **header encryption** so names are hidden), split into volumes of N MB (`.zip.001`
  or `.z01` style and `.7z.001`), "store already-compressed files" (jpg, mp4, zip …) to save time.
- ZipCrypto is never offered for new archives.
- Progress in bytes and files, pause and cancel; the archive is written to a temporary name and
  published at the end (as today).
- Sources and destination can be on any provider: sources stream through `open_read`, the archive
  streams to the destination through `open_write` (or a local temp file when the format needs
  seeking, with the space check).
- Optionally remember an archive password in the credential store, keyed by archive identity, when
  the person ticks "remember"; never by default.
- Tests: an encrypted 7z with header encryption lists only after the password; a split ZIP reopens
  with the existing multi-volume reader (0448); cancel leaves no partial archive.

## Agent Notes
- 2026-12-20 claude: drafted from the archive review.
