# 0497 More archive formats, and single-file bzip2/xz

Status: open
Priority: medium
Subsystem: backend, archives
Depends on: none

## Context
`fm-archive::detect_format` knows ZIP, 7z, RAR, tar (plain, gzip, bzip2, xz) and single-file gzip.
Gaps:
- **Bug:** any file starting with the bzip2 or xz magic is treated as a *tar* (`Tar(Bzip2)`,
  `Tar(Xz)`), so `notes.txt.bz2` or `dump.sql.xz` fails to open. Only gzip checks for the
  `ustar` header.
- **Zstandard** is missing: `.tar.zst` is the default for Arch packages, many software releases and
  modern backups; `.zst` single files are common for logs and dumps.
- Also missing: `.tar.lz4`/`.lz4`, `.tar.lzma`/`.lzma`, ISO 9660/UDF disc images, CAB, CPIO, and the
  package containers built on them (`.deb` = ar + tar, `.rpm` = cpio), and macOS `.dmg`
  (read-only, through `hdiutil attach -readonly -nobrowse` on macOS only).

## Acceptance Criteria
- bzip2 and xz detection checks for a tar header after decompressing the first block, like gzip;
  otherwise the file is a single compressed file shown as one entry (name without the suffix).
- New read-only formats: zstd (tar and single), lz4, lzma, ISO 9660 (with Joliet/Rock Ridge
  names) and UDF where a pure-Rust reader exists, CAB, ar/`.deb`, cpio/`.rpm` payload. Each gets
  listing, reading, extraction, the existing limits (entry count, expansion ratio) and fixtures.
- `.dmg` on macOS mounts read-only on browse and detaches when the location is left; other hosts
  report it unsupported.
- Tar listing cache (`tar_listing`) covers the new tar compressions.
- Tests: one fixture per format, plus `x.txt.bz2` and `x.sql.xz` single files.

## Agent Notes
- 2026-12-20 claude: drafted from the archive review. Reading AES ZIP, 7z AES and RAR passwords
  works today (tests in `fm-archive/tests`).
