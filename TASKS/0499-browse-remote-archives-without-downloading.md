# 0499 Browse remote archives without downloading them

Status: in-progress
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

## Start here
- `crates/fm-archive/src/lib.rs`: `ArchiveFileSystemProvider` and its `resolve` (copies remote
  archives to the session cache).
- `read_range` on providers: `crates/fm-vfs-sftp/src/provider.rs`, `fm-vfs-s3`, `fm-vfs-onedrive`.

## Steps
1. Add `RangeReader { provider, location, size, cache: LruCache<u64 /*block index*/, Bytes> }`
   implementing `Read + Seek` (blocking wrapper over async `read_range`, 256 KiB blocks, 64 blocks
   cache) in `crates/fm-archive/src/range_reader.rs`.
2. In `resolve`, for ZIP, unencrypted-header 7z and ISO on providers with `RANDOM_ACCESS`, open the
   reader over `RangeReader` instead of downloading.
3. Entry reads seek to the entry's local header and stream its compressed range.
4. For tar.gz, solid 7z and RAR keep the download, but report progress ("Downloading x of y to list
   this archive") through the operation/progress channel with cancel.
5. Count bytes read in tests with a counting provider wrapper.

## Verify
- Test with the S3 fixture: listing a 1 GiB ZIP (generated sparse fixture) reads < 1 MiB.
- `cargo nextest run -p fm-archive`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the archive review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **first slice done: ranged ZIP browsing; wiring and other formats open.** Status in-progress.
  - New `fm-archive/src/range_reader.rs`: `RangeReader` (blocking `Read + Seek` over a provider's
    `read_range`; 256 KiB blocks, 64-block LRU, cancellation, `RangeReadStats` counting requests
    and bytes; refuses providers without `RANDOM_ACCESS`), `list_remote_zip` and
    `read_remote_zip_entry`. `list_zip` was split so the same code lists a local file, a window
    or a range reader. A cancelled reader fails with a plain error (not `Interrupted`, which
    `read_exact` retries forever; that hung a test).
  - Tests (`tests/remote_zip.rs`, local provider as the ranged source): listing a 64 MiB stored ZIP
    reads under 1 MiB; reading one 16-byte entry reads under 2 MiB; a cancelled reader stops.
  - **Not done:** the archive provider is still path-based, so `resolve` is unchanged and nothing
    calls these functions yet (the remote-archive download lives outside `fm-archive`; hooking
    the `archive://` location of a remote file to `RangeReader` is the next step); 7z and ISO over
    ranges; streaming a compressed entry range (this reads the entry into memory with a limit);
    the "downloading x of y" progress with cancel for tar.gz/solid 7z/RAR; the block cache shared
    with nested archives; tests against the S3 and SFTP fixtures (the counting is done with the
    local provider); a 1 GiB fixture (64 MiB used to keep the test fast).
