# 0495 Cheaper copy verification and server-side hashes

Status: open
Priority: medium
Subsystem: backend, operations, remote
Depends on: 0493

## Context
With "verify transfer" on, `compare_copy` reads the source a second time and the copy in full after
the transfer. That costs three reads of the data. On local disks the copy is read back from the
page cache, so the check mostly compares memory with memory, not what reached the disk. On remote
destinations it downloads the whole file again. Several providers already compute hashes for free:
S3 (CRC32C/SHA-256 checksums, ETag for single-part), OneDrive (`quickXorHash`, `sha256Hash` for
some accounts), Nextcloud (`OC-Checksum`), and an SSH server can run `sha256sum`. SFTP checksums
today transfer the file to hash it (provider docs).

## Acceptance Criteria
- The source is hashed while it streams (BLAKE3 or the destination's native algorithm), so
  verification never re-reads the source.
- The destination is verified by its native hash when the provider returns one (S3, OneDrive,
  Nextcloud), else by reading it back. Local read-back bypasses the cache (`F_NOCACHE` on macOS,
  `posix_fadvise(DONTNEED)` after `fsync` on Linux, `FILE_FLAG_NO_BUFFERING` on Windows).
- `CHECKSUM` on SFTP uses `sha256sum`/`shasum -a 256` over an exec channel when the connection allows
  commands (0506), falling back to streaming.
- The operation report says per file how it was verified (native hash, read-back, not verified).
- Tests: a forced mismatch is caught on each path; the source is read once (counting reader).

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review.
