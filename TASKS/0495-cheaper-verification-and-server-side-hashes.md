# 0495 Cheaper copy verification and server-side hashes

Status: done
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
- 2026-12-21 claude: **second part done: native provider hashes, uncached read-back, per-file
  report.** Status stays in-progress only for the SFTP `sha256sum` criterion, which needs 0506's
  exec channel (`fm-ssh` has no exec-and-collect yet; 0506 also wants a human sign-off first).
  `RemoteCommand::Sha256` and `parse_sha256` exist; when 0506 lands, SFTP implements
  `native_hash`/`native_hash_algorithms` like the other providers and nothing else changes.
  - Trait: `FileSystemProvider::native_hash_algorithms()` (default none), `native_hash()` (default
    `None`), `open_read_for_verification()` (default `open_read`); `fm_vfs::{HashAlgorithm,
    NativeHash}`.
  - The copy hashes the stream with BLAKE3 plus the destination's algorithms in one pass
    (`SourceDigests`: MD5, SHA-1, SHA-256, QuickXor). If the destination reports an equal hash, the
    copy is not read back (`VerifiedByProviderHash`); any doubt (none, other algorithm, error,
    different value) reads the copy back, and a mismatch is still found there.
  - S3: `HeadObject` `ETag` = MD5 for a single-request upload (multipart or encrypted: none).
    OneDrive: `file.hashes` (SHA-256, SHA-1, else `quickXorHash`, base64). WebDAV: `oc:checksums`
    (Nextcloud/ownCloud SHA1/MD5, when the server holds one; we cannot send `OC-Checksum` on a
    streaming PUT, so it is often absent and the read-back is used).
  - Local read-back bypasses the page cache: `fsync` then `F_NOCACHE` (macOS) or
    `posix_fadvise(DONTNEED)` (Linux) through `rustix` (no `unsafe`). Windows only does the `fsync`:
    `FILE_FLAG_NO_BUFFERING` needs sector-aligned buffers, which the generic reader cannot give.
  - Report: `verifiedByProviderHash` (a subset of `verified`) in the operation DTO, event payload
    and the operation centre line.
  - Tests: digests against known vectors (QuickXor from the `quickxorhash` crate), a true provider
    hash verifies without reading back (the destination refuses reads), a wrong hash falls back and
    the mismatch is caught and not published, ETag, OneDrive hash and `oc:checksums` parsing, the
    uncached read returns the bytes.
- 2026-12-21 claude: SFTP server hashes done through 0506: `native_hash` runs `sha256sum`/`shasum -a 256`
  when the connection allows server commands, so a verified copy to such a server no longer reads
  the file back; without the setting it falls back to the read-back as before.
- 2026-12-30 claude: **checked every criterion against the code and closed the gaps.** Status stays
  in-progress only until the Windows code has run (it is cross-linted with tests, never executed).
  - Local copies are `ServerSideCopy`, so they had no digest and verification read the source
    again. A verified chunked copy now hashes what it reads (`CopyControl::request_digest`, holes
    included; `copy_file_range` and `CopyFileExW` are not used then).
  - A server-side copy is compared by the hashes of both files when the server has them; before,
    both were downloaded.
  - `CHECKSUM`: a SHA-256-only job asks `compute_sha256_on_server` (SFTP exec), else streams.
    Deliberately not `native_hash`: a hash recorded at upload time is not a checksum of the file.
  - Report: `verification.files` names each published file and its method, at most 200
    (unchecked ones take precedence), the rest counted in `filesOmitted`; sent once the operation
    ended and shown under the verification line.
  - A failed flush before the read-back was ignored, so a lost write could verify from the cache.
    It now fails the file.
  - Windows: unbuffered read-back (`uncached_read.rs`, safe, aligned buffer; a volume that refuses
    4 KiB alignment is read buffered) and `CopyFileExW` with progress, pause and cancel
    (`windows_copy.rs`, the only new `unsafe`; no maintained safe wrapper gives the callback).
    `CopyFileExW` always carries alternate data streams, so the "keep Windows streams" option no
    longer decides that for unverified local copies.
  - Limits: on macOS `F_NOCACHE` does not evict pages the write left cached. A resumed copy and a
    mismatch still read the source again; a clone or a server-side copy without hashes reads it
    once, to compare. S3 native hashes are single-request MD5 `ETag`s only.
- 2026-12-30 claude: **review fixes.** (1) A copy whose digest differs and that then cannot be
  compared is discarded as a mismatch (`verificationMismatchUnlocated`), not published as "not
  verified". (2) A verified move keeps the source of any file that could not be verified
  (`sourceKeptUnverified`). (3) Windows unbuffered read-back falls back to the cache only when the
  volume refuses unbuffered reads; other errors fail. (4) `CopyFileExW` copies are stripped of
  alternate streams the operation does not keep (`Zone.Identifier` stays). (5) Server-side copies
  are verified only by hashes computed now (`compute_sha256_on_server`, SFTP), never stored ones;
  others are read back. Windows code (3, 4) not compiled or run here; the Windows CI job does that.
- 2026-12-30 claude: **closed.** The Windows copy (`windows_copy`) and unbuffered read-back
  (`uncached_read`) tests ran and passed on `windows-latest` (CI run 52801053588).
