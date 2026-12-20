# 0495 Cheaper copy verification and server-side hashes

Status: in-progress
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

## Start here
- `crates/fm-application/src/operations/operation_planner/copy_compare.rs` (`compare_copy`).
- `crates/fm-application/src/operations/operation_planner/copy_item.rs` (verification call).
- Provider hash support: `CHECKSUM` capability in `crates/fm-vfs/src/provider.rs`.

## Steps
1. In the streaming copy (0493's writer) feed every chunk into a BLAKE3 hasher; store the source
   digest with the item.
2. Add `fn native_hash(&self, location) -> Option<NativeHash { algorithm, value }>` to the provider
   trait with default `None`. Implement: S3 (`x-amz-checksum-sha256` or CRC32C when uploaded with
   checksums; single-part ETag = MD5), OneDrive (`quickXorHash`), WebDAV Nextcloud (`OC-Checksum`).
3. When the destination returns a native hash, compute that algorithm on the stream too (add
   `quickxorhash`, `md5`, `sha2`, `crc32c` hashers as needed) and compare; no read-back.
4. Otherwise read the destination back once, bypassing the cache: macOS `fcntl(F_NOCACHE)`, Linux
   `fsync` + `posix_fadvise(POSIX_FADV_DONTNEED)` before reading, Windows `FILE_FLAG_NO_BUFFERING`
   (aligned reads).
5. Report per file in the operation summary: "verified by provider hash", "verified by read-back",
   "not verified".
6. SFTP over exec checksum is in 0506; leave a TODO-free hook (`native_hash` returns `None`).

## Verify
- Tests: forced mismatch caught on each path; source read exactly once (counting reader wrapper).
- `cargo nextest run -p fm-application copy`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **first part done: verification no longer re-reads the source.** In-progress.
  - `stream_pipeline::pump` hashes every byte it reads with BLAKE3 (when asked) and returns the
    byte count. For a verified copy that streamed the whole file, `copy_item` keeps `(digest,
    bytes)` and `check_copy_digest` reads only the copy back and compares. A mismatch falls back to
    the old `compare_copy` (source read again) so the report still says where they differ; an
    unreadable copy is still "not verified". Resumed copies (a prefix is skipped) and server-side
    copies have no digest and use the old comparison. Reads of the data drop from three to two.
  - Tests: the source is opened once (a source that changes from its second read on still
    verifies); a destination that reads back a flipped byte is caught with the exact offset; an
    unreadable destination is "not verified"; the digest covers every streamed byte. The two old
    tests that flipped the source on re-read now flip the destination's read-back instead, since
    the source is no longer re-read.
  - **Not done:** native provider hashes (`native_hash` on the trait; S3, OneDrive, Nextcloud) and
    the hashers they need; cache-bypassing read-back (`F_NOCACHE`, `fadvise`, `NO_BUFFERING`; the
    workspace forbids `unsafe`, so macOS needs a safe wrapper crate); `sha256sum` over SSH (0506);
    the per-file report of how a file was verified (DTO and UI change).
